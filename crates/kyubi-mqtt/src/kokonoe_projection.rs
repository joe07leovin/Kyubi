//! Kokonoe's projection (ADR 0018, M6 step 6): a sealed record becomes its
//! topic ([`TopicMap`]) and its JSON message ([`crate::payload`]).
//! Broker-agnostic, no I/O.
//!
//! | Record | Topic |
//! |---|---|
//! | `RawPayload` (live, backfill, operator) | the channel's `state` |
//! | `DataGap` | the channel's `state` |
//! | `GapRecovery` | the gap's channel's `_recovery` (meta tree) |
//!
//! A `GapRecovery` names its gap by [`RecordRef`], not by channel, so the
//! projection remembers each `DataGap`'s channel by `seq` as it sees it. The
//! publisher rebuilds its view from record 1 before the first publish, so
//! every gap is seen before its recovery. A recovery whose gap was not seen
//! (another log, or not a gap) is [`Projection::UnknownGap`], for the caller
//! to log. A channel with no point in the map is not published.
//!
//! The table is pruned by [`KokonoeProjection::delivered`]: a gap whose
//! recovery is `Full` or `NotRecoverable` is dropped once that recovery is
//! at or below the persisted position. Not at projection time: the view
//! rebuild and the replay both project the same recovery, and the second
//! must still resolve. A `Partial` recovery keeps the gap, so a later
//! recovery of it still routes.
//!
//! Whether a message is retained is the compacted view's call
//! ([`crate::kokonoe_view`]): a gap and a live value become the retained latest,
//! a late value only forward in source time, and a `_recovery` message never.

use std::collections::{BTreeMap, HashMap};

use crate::kokonoe_topic::{Topic, TopicMap};
use crate::payload::{PayloadContext, encode_with_layout};
use kyubi_core::ChannelId;
use kyubi_core::Envelope;
use kyubi_core::Record;
use kyubi_core::SeqId;
use kyubi_core::{LogId, RecordRef};
use kyubi_history_contract::{GapRecovery, RecoveryOutcome};
use kyubi_payload::{KokonoeMessage, MappingVersion, MessageKind};

/// A message ready to publish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projected {
    /// Where it goes.
    pub topic: Topic,
    /// The JSON message; its [`KokonoeMessage::kind`] says which topic.
    pub message: KokonoeMessage,
}

/// What a record projects to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Projection {
    /// Publish this.
    Publish(Projected),
    /// Not a point message, or its channel has no point.
    NotPublished,
    /// A `GapRecovery` whose gap record was not seen as a `DataGap` of this log.
    UnknownGap(RecordRef),
}

/// Turns sealed records of one log into topics and messages under one
/// mapping bundle.
#[derive(Debug, Clone)]
pub struct KokonoeProjection {
    log: LogId,
    map: TopicMap,
    mapping_version: Option<MappingVersion>,
    kinds: BTreeMap<ChannelId, String>,
    gaps: HashMap<SeqId, ChannelId>,
    /// Gap seq to the seq of the `Full`/`NotRecoverable` recovery that closed it.
    closed: HashMap<SeqId, SeqId>,
    /// The layout as the signed contract's lines respell it; `None` writes the topic tree's own.
    mapped: Option<crate::layout::Layout>,
}

impl KokonoeProjection {
    /// A projection of `log` through `map`, named by bundle
    /// `mapping_version` (`None` before any bundle exists).
    pub fn new(log: LogId, map: TopicMap, mapping_version: Option<MappingVersion>) -> Self {
        Self {
            log,
            map,
            mapping_version,
            kinds: BTreeMap::new(),
            gaps: HashMap::new(),
            closed: HashMap::new(),
            mapped: None,
        }
    }

    /// Write from a signed contract's lines: each line naming a central part respells the key
    /// of the role that carries it (data, `central-roles.toml`); no lines restores the layout.
    ///
    /// # Errors
    /// A line gives an empty key, or two roles the same key.
    pub fn map_lines(
        &mut self,
        lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
    ) -> Result<(), String> {
        if lines.is_empty() {
            self.mapped = None;
            return Ok(());
        }
        self.mapped = Some(mapped_layout(self.map.tree().layout(), lines)?);
        Ok(())
    }

    /// Sets the ontology kind (ADR 0017) carried in `channel`'s messages.
    pub fn with_kind(mut self, channel: ChannelId, kind: impl Into<String>) -> Self {
        self.kinds.insert(channel, kind.into());
        self
    }

    /// The topic map.
    pub fn map(&self) -> &TopicMap {
        &self.map
    }

    /// Gaps still in the table.
    pub fn known_gaps(&self) -> usize {
        self.gaps.len()
    }

    /// Records up to `through` are delivered and persisted: forgets the
    /// gaps closed by a final recovery at or below it.
    pub fn delivered(&mut self, through: SeqId) {
        let gaps = &mut self.gaps;
        self.closed.retain(|gap, recovery| {
            let keep = *recovery > through;
            if !keep {
                gaps.remove(gap);
            }
            keep
        });
    }

    /// Projects `envelope`. Call it in log order: a `DataGap` is remembered
    /// so its `GapRecovery` can be routed.
    pub fn project(&mut self, envelope: &Envelope) -> Projection {
        let Ok(view) = kyubi_observation_contract::reading_view(envelope) else {
            return Projection::NotPublished;
        };
        let envelope = &*view;
        let channel = match envelope.record() {
            Record::RawPayload(reading) => reading.channel.id(),
            Record::DataGap(gap) => {
                self.gaps.insert(envelope.id(), gap.channel);
                gap.channel
            }
            _ => {
                let Some(Ok(recovery)) = envelope.open::<GapRecovery>() else {
                    return Projection::NotPublished;
                };
                let known = (recovery.gap.log == self.log)
                    .then(|| self.gaps.get(&recovery.gap.seq).copied())
                    .flatten();
                match known {
                    Some(channel) => {
                        if !matches!(recovery.outcome, RecoveryOutcome::Partial(_)) {
                            self.closed.insert(recovery.gap.seq, envelope.id());
                        }
                        channel
                    }
                    None => return Projection::UnknownGap(recovery.gap),
                }
            }
        };
        self.project_channel(envelope, channel)
    }

    /// Projects a record without retaining gap state. The caller resolves a
    /// recovery's original gap from the same log before supplying its channel.
    pub fn project_resolved(
        &self,
        envelope: &Envelope,
        gap_channel: Option<ChannelId>,
    ) -> Projection {
        let Ok(view) = kyubi_observation_contract::reading_view(envelope) else {
            return Projection::NotPublished;
        };
        let envelope = &*view;
        let channel = match envelope.record() {
            Record::RawPayload(reading) => reading.channel.id(),
            Record::DataGap(gap) => gap.channel,
            _ => {
                let Some(Ok(recovery)) = envelope.open::<GapRecovery>() else {
                    return Projection::NotPublished;
                };
                match gap_channel {
                    Some(channel) if recovery.gap.log == self.log => channel,
                    _ => return Projection::UnknownGap(recovery.gap),
                }
            }
        };
        self.project_channel(envelope, channel)
    }

    fn project_channel(&self, envelope: &Envelope, channel: ChannelId) -> Projection {
        let Some(point) = self.map.point(&channel) else {
            return Projection::NotPublished;
        };
        let ctx = PayloadContext {
            point,
            mapping_version: self.mapping_version,
            kind: self.kinds.get(&channel).map(String::as_str),
        };
        let layout = self.mapped.as_ref().unwrap_or(self.map.tree().layout());
        let Some(message) = encode_with_layout(&self.log, envelope, &ctx, layout) else {
            return Projection::NotPublished;
        };
        let tree = self.map.tree();
        let topic = match message.kind() {
            MessageKind::State => tree.state(point),
            MessageKind::Recovery => tree.recovery(point),
        };
        Projection::Publish(Projected { topic, message })
    }
}

/// The publication layout under a signed map's lines: each line naming a central part respells
/// the payload key of the role that carries it (data, `central-roles.toml`). The publisher writes
/// with it, and anything generated to read what it publishes takes its keys from it, so the two
/// never hold two copies of the format.
///
/// # Errors
/// A line gives an empty key, or two roles the same key.
pub fn mapped_layout(
    layout: &crate::layout::Layout,
    lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
) -> Result<crate::layout::Layout, String> {
    let mut layout = layout.clone();
    layout.keys = kyubi_payload::wire::mapped_keys(
        &layout.keys,
        lines.iter().map(|l| (l.part.as_str(), l.field.as_str())),
    )?;
    Ok(layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kokonoe_topic::{PointPath, TopicTree};
    use kyubi_core::Chain;
    use kyubi_core::EdgeId;
    use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
    use kyubi_core::{DataGap, GapCause};
    use kyubi_core::{LateDelivery, Payload, RawReading};
    use kyubi_core::{MonoNs, RunId, TimestampMs};
    use kyubi_history_contract::{GapRecovery, RecoveryOutcome};

    fn sample_log() -> LogId {
        LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
    }

    fn channel(address: &str) -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new(address).unwrap(),
            encoding: PayloadEncoding::U8,
        }
    }

    fn value(ch: &SourceChannel, ms: i64, late: Option<LateDelivery>) -> Record {
        Record::RawPayload(RawReading {
            channel: ch.clone(),
            payload: Payload::from(vec![7]),
            run: RunId::new(1),
            t_wall: TimestampMs::new(ms),
            t_mono: MonoNs::new(0),
            t_origin: Some(TimestampMs::new(ms)),
            source_id: None,
            source_quality: None,
            late,
        })
    }

    fn gap(ch: &SourceChannel, ms: i64) -> Record {
        Record::DataGap(DataGap {
            channel: ch.id(),
            cause: GapCause::Disconnected,
            last_seen: TimestampMs::new(ms - 500),
            detected_at: TimestampMs::new(ms),
        })
    }

    fn at(n: u64) -> RecordRef {
        RecordRef {
            log: sample_log(),
            seq: SeqId::new(n).unwrap(),
        }
    }

    fn recovery(gap: RecordRef) -> Record {
        Record::of(&GapRecovery {
            gap,
            recovered: None,
            outcome: RecoveryOutcome::Full,
            dedupe: None,
        })
        .unwrap()
    }

    fn sealed(records: Vec<Record>) -> Vec<Envelope> {
        let mut chain = Chain::new(sample_log());
        records
            .into_iter()
            .map(|r| chain.append(r).unwrap())
            .collect()
    }

    fn projection(mapped: &SourceChannel) -> KokonoeProjection {
        let point = PointPath::unmapped(&mapped.device, &mapped.address).unwrap();
        let map = TopicMap::build(TopicTree::default(), [(mapped.id(), point)]).unwrap();
        KokonoeProjection::new(sample_log(), map, Some(MappingVersion::new(4)))
            .with_kind(mapped.id(), "tank")
    }

    fn topic(p: Projection) -> String {
        match p {
            Projection::Publish(m) => m.topic.as_str().to_owned(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn value_gap_and_backfill_go_to_state_recovery_to_the_gaps_signal() {
        let a = channel("a");
        let records = vec![
            value(&a, 1000, None),
            gap(&a, 3000),
            value(&a, 2000, Some(LateDelivery::Backfill { gap: at(2) })),
            recovery(at(2)),
        ];
        let mut p = projection(&a);
        let out: Vec<Projection> = sealed(records).iter().map(|e| p.project(e)).collect();
        let [v, g, b, r] = <[Projection; 4]>::try_from(out).unwrap();
        assert_eq!(topic(v), "kokonoe/_unmapped/plc/a/state");
        assert_eq!(topic(g), "kokonoe/_unmapped/plc/a/state");
        assert_eq!(topic(b), "kokonoe/_unmapped/plc/a/state");
        let Projection::Publish(r) = r else {
            panic!("recovery not published")
        };
        assert_eq!(r.topic.as_str(), "kokonoe-meta/_unmapped/plc/a/_recovery");
        assert_eq!(r.message.kind(), MessageKind::Recovery);
        let json: serde_json::Value = serde_json::from_str(r.message.as_str()).unwrap();
        assert_eq!(json["recovery"]["gapRecord"], at(2).to_string());
        assert_eq!(
            (json["mappingVersion"].as_u64(), json["kind"].as_str()),
            (Some(4), Some("tank"))
        );
    }

    #[test]
    fn reporting_receipt_publishes_exact_latest_value_with_its_own_evidence_reference() {
        let a = channel("a");
        let Record::RawPayload(last) = value(&a, 2000, None) else {
            panic!("fixture")
        };
        let receipt = kyubi_observation_contract::testing::receipt(last.clone(), 8);
        let row = Envelope::seal(
            SeqId::new(2).unwrap(),
            sample_log().genesis(),
            Record::of(&receipt).unwrap(),
        );
        let expected = Envelope::seal(row.id(), *row.prev_hash(), Record::RawPayload(last));
        let Projection::Publish(actual) = projection(&a).project(&row) else {
            panic!("receipt not published")
        };
        let Projection::Publish(wanted) = projection(&a).project(&expected) else {
            panic!("reading not published")
        };
        assert_eq!(actual.message.as_str(), wanted.message.as_str());
        let json: serde_json::Value = serde_json::from_str(actual.message.as_str()).unwrap();
        assert_eq!(json["seq"], 2);
    }

    #[test]
    fn a_changed_contract_line_respells_the_payload_key() {
        let a = channel("a");
        let envelope = sealed(vec![value(&a, 1000, None)]).remove(0);
        let mut p = projection(&a);
        let line = |field: &str| kyubi_adapter_contract::adapter_sink::MappedLine {
            part: "value".into(),
            field: field.into(),
            layout_column: false,
        };
        let json = |p: &mut KokonoeProjection| {
            let Projection::Publish(m) = p.project(&envelope) else {
                panic!("not published")
            };
            serde_json::from_str::<serde_json::Value>(m.message.as_str()).unwrap()
        };
        assert!(json(&mut p).get("value").is_some());
        p.map_lines(&[line("payload.measured")]).unwrap();
        let mapped = json(&mut p);
        assert!(mapped.get("measured").is_some() && mapped.get("value").is_none());
        // A line giving a key another role holds is refused; no lines restore the layout.
        assert!(p.map_lines(&[line("payload.quality")]).is_err());
        p.map_lines(&[]).unwrap();
        assert!(json(&mut p).get("value").is_some());
    }

    /// What a generated screen is told (the QueryRoles answer) is what is published: for the same
    /// signed lines, every reading's topic runs from `root` to `suffix` and every `field_<role>`
    /// key is in the payload; with no lines, the shipped spelling.
    #[test]
    fn the_answer_a_screen_gets_is_what_the_publisher_publishes() {
        let a = channel("a");
        let envelope = sealed(vec![value(&a, 1000, None)]).remove(0);
        let line = |part: &str, field: &str| kyubi_adapter_contract::adapter_sink::MappedLine {
            part: part.into(),
            field: field.into(),
            layout_column: false,
        };
        for lines in [vec![], vec![line("value", "payload.measured")]] {
            let mut p = projection(&a);
            p.map_lines(&lines).unwrap();
            let roles = crate::package::json_roles(p.map().tree().layout(), &lines).unwrap();
            let Projection::Publish(m) = p.project(&envelope) else {
                panic!("not published")
            };
            let topic = m.topic.as_str();
            assert!(topic.starts_with(&format!("{}/", roles["root"])), "{topic}");
            assert!(topic.ends_with(&format!("/{}", roles["suffix"])), "{topic}");
            let json: serde_json::Value = serde_json::from_str(m.message.as_str()).unwrap();
            for role in ["value", "source_time"] {
                let key = &roles[&format!("field_{role}")];
                assert!(json.get(key).is_some(), "{key} not in {json}");
            }
        }
    }

    #[test]
    fn a_recovery_of_an_unseen_gap_is_reported_not_published() {
        let a = channel("a");
        // Record 1 is a value, not a gap; record 9 does not exist.
        let records = vec![value(&a, 1000, None), recovery(at(1)), recovery(at(9))];
        let mut p = projection(&a);
        let out: Vec<Projection> = sealed(records).iter().map(|e| p.project(e)).collect();
        assert_eq!(out[1], Projection::UnknownGap(at(1)));
        assert_eq!(out[2], Projection::UnknownGap(at(9)));
    }

    #[test]
    fn a_channel_without_a_point_is_not_published_nor_its_recovery() {
        let (a, b) = (channel("a"), channel("b"));
        let records = vec![value(&b, 1000, None), gap(&b, 2000), recovery(at(2))];
        let mut p = projection(&a);
        let out: Vec<Projection> = sealed(records).iter().map(|e| p.project(e)).collect();
        assert!(
            out.iter().all(|x| *x == Projection::NotPublished),
            "{out:?}"
        );
    }

    fn recovery_with(gap: RecordRef, outcome: RecoveryOutcome) -> Record {
        Record::of(&GapRecovery {
            gap,
            recovered: None,
            outcome,
            dedupe: None,
        })
        .unwrap()
    }

    #[test]
    fn final_recovery_prunes_its_gap_once_delivered_not_before() {
        use kyubi_history_contract::NotRecoverableReason;
        let a = channel("a");
        let records = vec![
            gap(&a, 1000),
            gap(&a, 2000),
            recovery_with(at(1), RecoveryOutcome::Full),
            recovery_with(
                at(2),
                RecoveryOutcome::NotRecoverable(NotRecoverableReason::NoHistory),
            ),
        ];
        let mut p = projection(&a);
        let envs = sealed(records);
        for e in &envs {
            p.project(e);
        }
        // Both closed, neither delivered: a replay of the recovery still resolves.
        assert_eq!(p.known_gaps(), 2);
        assert!(matches!(p.project(&envs[2]), Projection::Publish(_)));
        p.delivered(SeqId::new(3).unwrap());
        assert_eq!(p.known_gaps(), 1);
        p.delivered(SeqId::new(4).unwrap());
        assert_eq!(p.known_gaps(), 0);
    }

    #[test]
    fn a_partial_recovery_keeps_the_gap_so_a_later_one_resolves() {
        use kyubi_history_contract::PartialReason;
        let a = channel("a");
        let records = vec![
            gap(&a, 1000),
            recovery_with(at(1), RecoveryOutcome::Partial(PartialReason::CutShort)),
            recovery_with(at(1), RecoveryOutcome::Full),
        ];
        let mut p = projection(&a);
        let envs = sealed(records);
        assert!(matches!(p.project(&envs[0]), Projection::Publish(_)));
        assert!(matches!(p.project(&envs[1]), Projection::Publish(_)));
        p.delivered(SeqId::new(2).unwrap());
        // Still open: the partial recovery did not close it.
        assert_eq!(p.known_gaps(), 1);
        assert!(matches!(p.project(&envs[2]), Projection::Publish(_)));
        p.delivered(SeqId::new(3).unwrap());
        assert_eq!(p.known_gaps(), 0);
    }
}
