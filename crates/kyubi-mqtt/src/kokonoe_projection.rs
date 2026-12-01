//! Kokonoe's projection (ADR 0018, M6 step 6; hole 60): a sealed record becomes its topic
//! ([`TopicMap`], MQTT's own addressing from the site's map) and the message the CLR writer
//! encodes under the connection's format. The body is never built here: it is the writer's.
//!
//! | Record | Topic |
//! |---|---|
//! | A reading (live, backfill, operator, a fold receipt's latest) | the channel's `state` |
//! | `DataGap` | the channel's `state` |
//! | A context set | one retained message per asset on the addressing's context topic, published by the package ([`KokonoeProjection::context`]) |
//!
//! Every other kind is what the format says of it: declared not sent (with why, shown on "Will
//! send"), or refused (a loss the host sets aside). A channel with no point in the map is not
//! published (the output's selection).
//!
//! Records are read in log order, and a reading resolves against the context in force at its
//! position. The reader as it stood after each context record is kept by position, so a record
//! read again (a republish after a lost session, a preview) reads exactly as it did the first
//! time; [`KokonoeProjection::delivered`] forgets the readers no undelivered record needs.
//!
//! Whether a message is retained is the compacted view's call ([`crate::kokonoe_view`]): a gap
//! and a live value become the retained latest, a late value only forward in source time.

use std::collections::BTreeMap;

use crate::kokonoe_topic::{Topic, TopicMap};
use kyubi_clr::output::{EncodedMessage, ReadContext};
use kyubi_clr::writer::{Batch, NotSent, Writer};
use kyubi_core::{ChannelId, Envelope, LogId, Record, SeqId};

/// A message ready to publish.
#[derive(Debug, Clone)]
pub struct Projected {
    pub topic: Topic,
    /// The message the writer encoded.
    pub message: EncodedMessage,
}

#[derive(Debug, Clone)]
pub enum Projection {
    Publish(Box<Projected>),
    /// Not a point message: a context set (the package publishes it as context), or a channel
    /// with no point in the map.
    NotPublished,
    /// The format declares this kind not sent, with why.
    NotSent(NotSent),
    /// The format refuses this record, with why: a loss the host records.
    Refused(String),
}

/// Turns sealed records of one log into topics and messages.
#[derive(Debug, Clone)]
pub struct KokonoeProjection {
    map: TopicMap,
    writer: Writer,
    /// The reader before any context record was read.
    base: ReadContext,
    /// The reader as it stood after each context record read, by the record's position.
    readers: BTreeMap<SeqId, ReadContext>,
    /// Records already projected for a batch the package is delivering, by position.
    prepared: BTreeMap<SeqId, Projection>,
    /// What the messages of the batches prepared since the package last took it were written
    /// without (the package takes it after each delivery; only a confirmation hands it on).
    lost: kyubi_clr::lost::LossTally,
}

impl KokonoeProjection {
    /// A projection of `log` through `map`, written by `writer` (its format and addressing),
    /// opened here on `log`.
    #[must_use]
    pub fn new(log: LogId, map: TopicMap, mut writer: Writer) -> Self {
        writer.open(log.clone());
        let base = writer.reader().cloned().unwrap_or_else(|| {
            ReadContext::new(
                log,
                kyubi_adapter_contract::sample_reading::Sources::shipped(),
            )
        });
        Self {
            map,
            writer,
            base,
            readers: BTreeMap::new(),
            prepared: BTreeMap::new(),
            lost: kyubi_clr::lost::LossTally::default(),
        }
    }

    /// The contract the next records are written under, as the host cites it.
    pub fn contract(&mut self, cited: Option<&str>) {
        self.writer.contract(cited);
        // A message prepared under another contract is written again under this one.
        self.prepared.clear();
    }

    /// The record in force before where delivery resumes, from the host: the reader after it is
    /// kept at its position, as if this projection had read it.
    pub fn resume(&mut self, in_force: &Envelope) {
        let mut writer = self.writer.clone();
        writer.open(self.base.log().clone());
        writer.resume(in_force);
        if let Some(reader) = writer.reader() {
            self.readers
                .entry(in_force.id())
                .or_insert_with(|| reader.clone());
        }
    }

    pub fn map(&self) -> &TopicMap {
        &self.map
    }

    /// The writer: its profile is the one answer to what a message holds.
    pub fn writer(&self) -> &Writer {
        &self.writer
    }

    fn reader_at(&self, at: SeqId) -> ReadContext {
        self.readers
            .range(..at)
            .next_back()
            .map_or_else(|| self.base.clone(), |(_, r)| r.clone())
    }

    fn is_context(envelope: &Envelope) -> bool {
        <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
            &envelope.record().kind(),
        )
    }

    /// The point channel a reading or a gap is published for.
    fn channel(envelope: &Envelope) -> Option<ChannelId> {
        let view = kyubi_observation_contract::reading_view(envelope).ok()?;
        match view.record() {
            Record::RawPayload(reading) => Some(reading.channel.id()),
            Record::DataGap(gap) => Some(gap.channel),
            _ => None,
        }
    }

    /// Projects `envelope`. Call it in log order: a context record read here is in force for the
    /// readings after it.
    pub fn project(&mut self, envelope: &Envelope) -> Projection {
        if let Some(prepared) = self.prepared.remove(&envelope.id()) {
            return prepared;
        }
        self.projected(envelope, None)
    }

    /// Projects `envelope`, counting in `lost` what the messages it writes are written without.
    fn projected(
        &mut self,
        envelope: &Envelope,
        lost: Option<&mut kyubi_clr::lost::LossTally>,
    ) -> Projection {
        let context = Self::is_context(envelope);
        let channel = Self::channel(envelope);
        let topic = channel
            .and_then(|c| self.map.point(&c))
            .map(|p| self.map.tree().state(p));
        if channel.is_some() && topic.is_none() {
            return Projection::NotPublished;
        }
        let batch = match self.writer.messages_from(
            self.reader_at(envelope.id()),
            std::slice::from_ref(envelope),
        ) {
            Ok(batch) => batch,
            Err(error) => return Projection::Refused(error.to_string()),
        };
        if context {
            self.readers.insert(envelope.id(), batch.reader().clone());
        }
        // A context set's messages are the package's to publish (one per thing); every one of
        // them is sent with the batch, so each counts.
        if let Some(lost) = lost
            && batch.refused.is_none()
        {
            lost.count(batch.items.iter().map(|(at, m)| (*at, m)));
        }
        let Batch {
            mut items,
            refused,
            mut not_sent,
            ..
        } = batch;
        if let Some((_, why)) = refused {
            return Projection::Refused(why);
        }
        if let Some(declared) = not_sent.pop() {
            return Projection::NotSent(declared);
        }
        match (items.pop(), topic) {
            (Some((_, message)), Some(topic)) => {
                Projection::Publish(Box::new(Projected { topic, message }))
            }
            (_, None) if context => Projection::NotPublished,
            (Some(_), None) => {
                Projection::Refused("this output has no topic for this record's kind".into())
            }
            (None, _) => Projection::Refused("the format wrote nothing for this record".into()),
        }
    }

    /// Projects a batch the package is about to deliver, in log order, and keeps each result
    /// for the publisher. The first record the format refuses, with why, ends the batch: none
    /// after it is projected.
    pub fn prepare(&mut self, envelopes: &[Envelope]) -> Option<(SeqId, String)> {
        let mut lost = std::mem::take(&mut self.lost);
        let mut refused = None;
        for envelope in envelopes {
            self.prepared.remove(&envelope.id());
            match self.projected(envelope, Some(&mut lost)) {
                Projection::Refused(why) => {
                    refused = Some((envelope.id(), why));
                    break;
                }
                projected => {
                    self.prepared.insert(envelope.id(), projected);
                }
            }
        }
        self.lost = lost;
        refused
    }

    /// What the messages of the batches prepared since the last call were written without:
    /// the package takes it once per delivery and hands it to the host with the confirmation.
    pub fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.lost.take()
    }

    /// A context set's messages: each one's topic (the addressing's context topic, its parts
    /// joined as MQTT levels) and bytes, one per asset the set holds or closes (the addressing's
    /// `each`). None for a record that is not a context set.
    ///
    /// # Errors
    /// The format refuses it, or a message has no topic.
    pub fn context(&self, envelope: &Envelope) -> Result<Vec<(String, Vec<u8>)>, String> {
        if !Self::is_context(envelope) {
            return Ok(Vec::new());
        }
        let batch = self
            .writer
            .messages_from(
                self.reader_at(envelope.id()),
                std::slice::from_ref(envelope),
            )
            .map_err(|e| e.to_string())?;
        if let Some((_, why)) = batch.refused {
            return Err(why);
        }
        if let Some(n) = batch.not_sent.first() {
            return Err(format!(
                "this output's format does not send a context set: {}",
                n.why
            ));
        }
        batch
            .items
            .into_iter()
            .map(|(_, message)| {
                if message.topic().is_empty() {
                    return Err("this output's addressing names no context topic".to_owned());
                }
                Ok((message.topic().join("/"), message.bytes().to_vec()))
            })
            .collect()
    }

    /// Records up to `through` are delivered and persisted: forgets the readers only earlier
    /// records needed (the newest one at or before `through` stays) and what was prepared for
    /// them.
    pub fn delivered(&mut self, through: SeqId) {
        if let Some(keep) = self
            .readers
            .range(..=through)
            .next_back()
            .map(|(at, _)| *at)
        {
            self.readers.retain(|at, _| *at >= keep);
        }
        self.prepared.retain(|at, _| *at > through);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::kokonoe_topic::{PointPath, TopicTree};
    use kyubi_core::{
        Chain, ChannelAddress, DataGap, DeviceId, EdgeId, GapCause, LateDelivery, MonoNs, Payload,
        PayloadEncoding, RawReading, RecordRef, RunId, SourceChannel, TimestampMs,
    };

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
            lost: None,
        })
    }

    fn sealed(log: &LogId, records: Vec<Record>) -> Vec<Envelope> {
        let mut chain = Chain::new(log.clone());
        records
            .into_iter()
            .map(|r| chain.append(r).unwrap())
            .collect()
    }

    fn projection_on(log: &LogId, mapped: &SourceChannel, writer: Writer) -> KokonoeProjection {
        let point = PointPath::unmapped(&mapped.device, &mapped.address).unwrap();
        let map = TopicMap::build(TopicTree::default(), [(mapped.id(), point)]).unwrap();
        KokonoeProjection::new(log.clone(), map, writer)
    }

    fn projection(mapped: &SourceChannel) -> KokonoeProjection {
        projection_on(
            &sample_log(),
            mapped,
            crate::package::json_writer(None).unwrap(),
        )
    }

    fn published(p: Projection) -> Projected {
        match p {
            Projection::Publish(m) => *m,
            other => panic!("{other:?}"),
        }
    }

    fn body(m: &Projected) -> serde_json::Value {
        serde_json::from_slice(m.message.bytes()).unwrap()
    }

    /// A value, a gap and a backfill go to the channel's state topic (the topic rule as it
    /// always was), each body the writer's readable JSON for its record.
    #[test]
    fn value_gap_and_backfill_go_to_state_with_the_writers_body() {
        let a = channel("a");
        let log = sample_log();
        let records = vec![
            value(&a, 1000, None),
            gap(&a, 3000),
            value(
                &a,
                2000,
                Some(LateDelivery::Backfill {
                    gap: RecordRef {
                        log: log.clone(),
                        seq: SeqId::new(2).unwrap(),
                    },
                }),
            ),
        ];
        let mut p = projection(&a);
        let envelopes = sealed(&log, records);
        let out: Vec<Projected> = envelopes.iter().map(|e| published(p.project(e))).collect();
        for m in &out {
            assert_eq!(m.topic.as_str(), "kokonoe/_unmapped/plc/a/state");
        }
        assert_eq!(body(&out[0])["readable"]["value"], 7);
        assert_eq!(body(&out[0])["position"], 1);
        assert_eq!(body(&out[1])["gap"]["cause"], GapCause::Disconnected.code());
        assert_eq!(body(&out[2])["readable"]["time"], 2000);
    }

    /// A fold receipt publishes its latest reading, written by the writer like that reading.
    #[test]
    fn a_reporting_receipt_publishes_its_latest_reading() {
        let a = channel("a");
        let Record::RawPayload(last) = value(&a, 2000, None) else {
            panic!("fixture")
        };
        let receipt = kyubi_observation_contract::testing::receipt(last, 8);
        let row = Envelope::seal(
            SeqId::new(2).unwrap(),
            sample_log().genesis(),
            Record::of(&receipt).unwrap(),
        );
        let actual = body(&published(projection(&a).project(&row)));
        assert_eq!(actual["readable"]["value"], 7);
        assert_eq!(actual["readable"]["messages"], 8);
        assert_eq!(actual["position"], 2);
    }

    /// A kind the format declares not sent is said so, with why; a channel with no point is
    /// not published; nothing is dropped unsaid.
    #[test]
    fn a_declared_kind_is_not_sent_and_a_channel_without_a_point_is_not_published() {
        let (a, b) = (channel("a"), channel("b"));
        let mut p = projection(&a);
        let checks = kyubi_core::testing::sealed_chain(&sample_log(), 1);
        match p.project(&checks[0]) {
            Projection::NotSent(n) => {
                assert_eq!(n.kind, "CheckResult");
                assert!(!n.why.is_empty());
            }
            other => panic!("{other:?}"),
        }
        for e in &sealed(&sample_log(), vec![value(&b, 1000, None), gap(&b, 2000)]) {
            assert!(matches!(p.project(e), Projection::NotPublished));
        }
    }

    /// A reading read again after later context sets (a republish after a lost session) reads
    /// exactly as it did the first time; once delivered, the readers before it are forgotten.
    #[test]
    fn a_record_read_again_reads_as_the_first_time() {
        let evidence = kyubi_context_contract::testing::evidence();
        let channel = match evidence[1].record() {
            Record::RawPayload(r) => r.channel.clone(),
            _ => panic!("fixture"),
        };
        let mut p = projection_on(
            &kyubi_core::testing::sample_log(),
            &channel,
            crate::package::json_writer(None).unwrap(),
        );
        let first: Vec<Projection> = evidence.iter().map(|e| p.project(e)).collect();
        let again = p.project(&evidence[1]);
        let bytes = |p: &Projection| match p {
            Projection::Publish(m) => m.message.bytes().to_vec(),
            other => panic!("{other:?}"),
        };
        assert_eq!(bytes(&first[1]), bytes(&again));
        assert_eq!(
            body(&published(again))["context"]["machine"],
            "tank",
            "resolved against the context in force at its position"
        );
        assert!(
            matches!(first[0], Projection::NotPublished),
            "a context set"
        );
        assert_eq!(p.readers.len(), 2);
        p.delivered(evidence[4].id());
        assert_eq!(p.readers.len(), 1, "only the newest reader at or before it");
    }

    /// A context set goes out as one retained message per asset, each on exactly the topic the
    /// rule before the CLR writer published it on (the layout render that lived in
    /// `kyubi_sink_context`, whose output is kept as `tests/fixtures/context-documents-before.json`):
    /// the log's genesis and the asset's identity as it is (a space, a `/`, a `%`, a non-ASCII
    /// letter), a removed asset too, under the output's selection or none. Beside Sparkplug the
    /// documents themselves are the CLR's too (`context-documents`), byte for byte what the old
    /// render wrote. An identity no MQTT topic can hold (a wildcard) is refused, never published.
    #[test]
    fn context_topics_are_the_old_rules_byte_for_byte() {
        use kyubi_context_contract::context_rows::Snapshot;
        #[derive(serde::Deserialize)]
        struct Before {
            set: usize,
            selection: String,
            topic: String,
            body: String,
        }
        let before: Vec<Before> = serde_json::from_str(include_str!(
            "../tests/fixtures/context-documents-before.json"
        ))
        .unwrap();
        let log = kyubi_core::testing::sample_log();
        let evidence = kyubi_context_contract::testing::evidence();
        let open = |e: &Envelope| e.open::<Snapshot>().unwrap().unwrap();
        let first = open(&evidence[0]);
        let second = open(&evidence[3]);
        let assets: Vec<String> = first
            .things
            .iter()
            .filter(|t| t.entity == "asset")
            .map(|t| t.id.clone())
            .collect();
        assert_eq!(assets.len(), 2, "the fixture's line and tank");
        // The same set with the tank's identity spelt `id`.
        let renamed = |s: &Snapshot, id: &str| -> Snapshot {
            let quoted = serde_json::to_string(id).unwrap();
            let text = serde_json::to_string(s)
                .unwrap()
                .replace(&assets[1], &quoted[1..quoted.len() - 1]);
            serde_json::from_str(&text).unwrap()
        };
        let hostile = "Tank 1/ä%~";
        let named = renamed(&first, hostile);
        // The line removed: its document is published once more, closed.
        let mut removed = named.clone();
        removed
            .things
            .retain(|t| t.id != assets[0] && t.entity != "part");
        removed.version = "approved-c".into();
        removed.valid_from = 3000;
        removed.current.clear();
        removed.closed.clear();
        removed.transition(Some(&named)).unwrap();
        let mut chain = Chain::new(log.clone());
        let sets: Vec<Envelope> = [first, second, named.clone(), removed]
            .iter()
            .map(|s| chain.append(Record::of(s).unwrap()).unwrap())
            .collect();
        let layout = kyubi_sink_context::publication::Layout::load("layout.toml").unwrap();
        let point = kyubi_context_contract::testing::channel().id().to_string();
        let mut compared = 0;
        for (name, selection) in [
            ("all", None),
            ("point", Some(std::collections::BTreeSet::from([point]))),
        ] {
            let writer = crate::package::json_writer(None).unwrap();
            let writer = match &selection {
                Some(ids) => writer.admitting(ids.clone()),
                None => writer,
            };
            let p = projection_on(&log, &channel("a"), writer);
            let documents =
                crate::package::context_writer(&layout, None, selection.clone(), &log).unwrap();
            for (n, e) in sets.iter().enumerate() {
                let old: Vec<(&str, &str)> = before
                    .iter()
                    .filter(|b| b.set == n && b.selection == name)
                    .map(|b| (b.topic.as_str(), b.body.as_str()))
                    .collect();
                assert!(!old.is_empty());
                let new: Vec<String> = p
                    .context(e)
                    .unwrap()
                    .into_iter()
                    .map(|(topic, bytes)| {
                        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                        assert!(!body["context"]["set"].is_null(), "{body}");
                        topic
                    })
                    .collect();
                let topics: Vec<&str> = old.iter().map(|(t, _)| *t).collect();
                assert_eq!(new, topics, "position {}", e.id());
                let written = crate::package::documents(&documents, e).unwrap();
                let written: Vec<(&str, &str)> = written
                    .iter()
                    .map(|(t, b)| (t.as_str(), std::str::from_utf8(b).unwrap()))
                    .collect();
                assert_eq!(written, old, "position {}, selection {name}", e.id());
                compared += old.len();
            }
            assert!(
                p.context(&sets[2])
                    .unwrap()
                    .iter()
                    .any(|(topic, _)| topic.ends_with(&format!("/{hostile}")))
            );
        }
        assert_eq!(compared, before.len(), "every document kept is compared");
        // A wildcard in an identity: refused, as no broker takes it.
        let wild = chain
            .append(Record::of(&renamed(&open(&evidence[0]), "tank/+")).unwrap())
            .unwrap();
        let p = projection_on(
            &log,
            &channel("a"),
            crate::package::json_writer(None).unwrap(),
        );
        let refused = p.context(&wild).unwrap_err();
        assert!(refused.contains("can never hold"), "{refused}");
        assert!(p.context(&evidence[1]).unwrap().is_empty(), "a reading");
    }

    /// Every value kind, with its edge cases (integers past 2^53, NaN and infinity, bytes,
    /// embedded JSON, text with quotes and NUL), is published as the readable JSON profile
    /// writes it, and a value it cannot carry is no value and a recorded loss (holes 55, 58).
    #[test]
    fn every_value_kind_is_published_as_the_format_writes_it() {
        use kyubi_clr::writer::matrix;
        let log = sample_log();
        let values: Vec<_> = matrix::json_values().into_iter().map(|(v, _)| v).collect();
        let envelopes = matrix::readings(&log, &values);
        let points = envelopes.iter().map(|e| match e.record() {
            Record::RawPayload(r) => (
                r.channel.id(),
                PointPath::unmapped(&r.channel.device, &r.channel.address).unwrap(),
            ),
            other => panic!("{other:?}"),
        });
        let map = TopicMap::build(TopicTree::default(), points).unwrap();
        let mut p = KokonoeProjection::new(log, map, crate::package::json_writer(None).unwrap());
        let messages: Vec<_> = envelopes
            .iter()
            .map(|e| (e.id(), published(p.project(e)).message))
            .collect();
        matrix::assert_json_messages(&messages);
    }

    /// A batch is prepared in log order: the first refused record ends it, with why, and the
    /// records before it are kept for the publisher.
    #[test]
    fn a_prepared_batch_stops_at_the_first_refused_record() {
        // A profile that neither writes nor declares a check result refuses it.
        let shipped = kyubi_clr::writer::shipped_profile("readable-json").unwrap();
        let line = shipped
            .lines()
            .find(|l| l.starts_with("CheckResult = "))
            .unwrap();
        let strict = Writer::load(
            &kyubi_clr::writer::shipped_formats().unwrap(),
            &shipped.replace(line, ""),
        )
        .unwrap()
        .addressed(
            include_str!("../../../connectors/native-mqtt/addressing.toml"),
            |_| None,
        )
        .unwrap();
        let log = sample_log();
        let a = channel("a");
        let mut p = projection_on(&log, &a, strict);
        let mut chain = Chain::new(log.clone());
        let good = chain.append(value(&a, 1000, None)).unwrap();
        let check = kyubi_core::testing::sealed_chain(&log, 1).remove(0);
        let check = chain.append(check.record().clone()).unwrap();
        let after = chain.append(value(&a, 2000, None)).unwrap();
        let (at, why) = p
            .prepare(&[good.clone(), check.clone(), after.clone()])
            .expect("a kind the format does not know is refused");
        assert_eq!(at, check.id());
        assert!(why.contains("CheckResult"), "{why}");
        assert!(matches!(p.project(&good), Projection::Publish(_)));
        // Nothing after the refused record was prepared: it is read when it comes.
        assert!(!p.prepared.contains_key(&after.id()));
    }
}
