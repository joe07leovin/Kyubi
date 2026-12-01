//! One output's writer (hole 60): a format is chosen only among what the output serves, at its
//! own version and family; a batch reads on a copy of the reader, so a retried batch reads as
//! it did the first time; the one emitted-fields answer.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_sink::MappedLine;
use kyubi_clr::writer::Writer;

const JSON: &str = "family = \"json\"\n";
/// Every record posted to one place, as a path segment (the webhook's own rule, as data).
const ADDRESSING: &str = "[readings]\nescape = { keep = \"A-Za-z0-9-_.~\", other = \"percent\" }\n[context]\nescape = { keep = \"A-Za-z0-9-_.~\", other = \"percent\" }\n";

fn served(formats: &[&str]) -> Vec<String> {
    formats.iter().map(|f| (*f).to_owned()).collect()
}

#[test]
fn a_format_is_written_only_as_served_at_its_own_version_and_family() {
    let serves = served(&["readable-json@2"]);
    assert_eq!(
        Writer::selected(None, JSON, &serves)
            .unwrap()
            .profile()
            .cite(),
        "readable-json@2"
    );
    let refused = |format: &str, accepted: &str, serves: &[String]| {
        Writer::selected(Some(format), accepted, serves).unwrap_err()
    };
    assert!(refused("readable-row@1", JSON, &serves).contains("does not write format"));
    // Served, but this build has another version: refused, never written in its place.
    let wrong = served(&["readable-json@1"]);
    assert!(refused("readable-json@1", JSON, &wrong).contains("is not here"));
    assert!(refused("readable-json", JSON, &served(&["readable-json"])).contains("no version"));
    assert!(refused("no-such@1", JSON, &served(&["no-such@1"])).contains("not shipped"));
    // A row profile for a transport that sends messages.
    let rows = served(&["readable-row@6"]);
    assert!(refused("readable-row@6", JSON, &rows).contains("this output sends"));
    assert!(Writer::selected(None, "family = \"tea\"\n", &serves).is_err());
    assert!(Writer::selected(None, JSON, &[]).is_err());
}

#[test]
fn describe_answers_only_the_fields_the_profile_writes_and_each_once() {
    let writer = Writer::selected(None, JSON, &served(&["readable-json@2"])).unwrap();
    let line = |part: &str, field: &str| MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    };
    let lines = [
        line("value", "readable.value"),
        line("signal", "readable.tag"),
        line("value", "readable.value"),
        line("site", "site"),
    ];
    let answered: Vec<&str> = writer
        .answered(&lines)
        .into_iter()
        .map(|l| l.field.as_str())
        .collect();
    assert_eq!(answered, ["readable.value", "site"]);
}

#[test]
fn a_retried_batch_reads_as_the_first_time_and_a_confirmed_one_moves_the_reader() {
    let mut writer = Writer::selected(None, JSON, &served(&["readable-json@2"]))
        .unwrap()
        .addressed(ADDRESSING, |_| None)
        .unwrap();
    writer.open(kyubi_core::testing::sample_log());
    writer.contract(Some("lake@3"));
    let evidence = kyubi_context_contract::testing::evidence();
    let bodies = |batch: &kyubi_clr::writer::Batch<kyubi_clr::output::EncodedMessage>| {
        batch
            .items
            .iter()
            .map(|(_, m)| m.bytes().to_vec())
            .collect::<Vec<_>>()
    };
    // The first record (a context set) read and confirmed; the readings after it resolve.
    let first = writer.messages(&evidence[..1]).unwrap();
    writer.commit(&first);
    let rest = &evidence[1..];
    let tried = writer.messages(rest).unwrap();
    let retried = writer.messages(rest).unwrap();
    assert_eq!(bodies(&tried), bodies(&retried), "a retry reads the same");
    let body: serde_json::Value = serde_json::from_slice(tried.items[0].1.bytes()).unwrap();
    assert_eq!(body["context"]["machine"], "tank");
    assert_eq!(
        (&body["contract"], &body["contract_version"]),
        (&"lake".into(), &3.into())
    );
    // Not committed: a reader opened afresh resolves none of it.
    writer.open(kyubi_core::testing::sample_log());
    let fresh = writer.messages(rest).unwrap();
    let body: serde_json::Value = serde_json::from_slice(fresh.items[0].1.bytes()).unwrap();
    assert!(body["context"]["machine"].is_null());
    assert!(
        !fresh.items[0].1.losses().is_empty(),
        "the missing context is a recorded loss"
    );
    // A contract that does not read writes version 0 under no name, never a guess.
    writer.contract(Some("no version"));
    let body: serde_json::Value =
        serde_json::from_slice(writer.messages(rest).unwrap().items[0].1.bytes()).unwrap();
    assert_eq!(
        (&body["contract"], &body["contract_version"]),
        (&"".into(), &0.into())
    );
}

#[test]
fn nothing_is_confirmed_silently_a_kind_is_written_declared_not_sent_or_refused() {
    let mut writer = Writer::selected(None, JSON, &served(&["readable-json@2"]))
        .unwrap()
        .addressed(ADDRESSING, |_| None)
        .unwrap();
    writer.open(kyubi_core::testing::sample_log());
    // Check results: declared not sent by the profile, each with its kind and why.
    let checks = kyubi_core::testing::sealed_chain(&kyubi_core::testing::sample_log(), 3);
    let batch = writer.messages(&checks).unwrap();
    assert!(batch.items.is_empty() && batch.refused.is_none());
    assert_eq!(batch.not_sent.len(), 3);
    for (n, (record, said)) in checks.iter().zip(&batch.not_sent).enumerate() {
        assert_eq!(said.at, record.id(), "{n}");
        assert_eq!(said.kind, "CheckResult");
        assert!(said.why.contains("log view"), "{}", said.why);
    }
    // A gap is written, keyed and addressed as its channel's readings are.
    let log = kyubi_core::testing::sample_log();
    let mut chain = kyubi_core::Chain::new(log.clone());
    let channel = kyubi_core::ChannelId::from_hash(kyubi_core::Hash32::from_bytes([7; 32]));
    let gap = chain
        .append(kyubi_core::Record::DataGap(kyubi_core::DataGap {
            channel,
            cause: kyubi_core::GapCause::DiskLow,
            last_seen: kyubi_core::TimestampMs::new(10),
            detected_at: kyubi_core::TimestampMs::new(20),
            lost: Some(kyubi_core::Lost {
                values: 4,
                first: kyubi_core::TimestampMs::new(11),
                last: kyubi_core::TimestampMs::new(19),
            }),
        }))
        .unwrap();
    writer.open(log);
    let batch = writer.messages(std::slice::from_ref(&gap)).unwrap();
    assert!(batch.not_sent.is_empty() && batch.refused.is_none());
    let body: serde_json::Value = serde_json::from_slice(batch.items[0].1.bytes()).unwrap();
    assert_eq!(body["gap"]["point_id"], channel.to_string());
    assert_eq!(body["gap"]["cause"], kyubi_core::GapCause::DiskLow.code());
    assert_eq!(
        (&body["gap"]["from"], &body["gap"]["detected"]),
        (&10.into(), &20.into())
    );
    assert_eq!(body["gap"]["lost"], 4);
    assert!(body.get("readable").is_none(), "{body}");
    // A kind the profile neither writes nor declares is refused (the host sets it aside, a
    // recorded loss), never confirmed with no message.
    let shipped = kyubi_clr::writer::shipped_profile("readable-json").unwrap();
    let line = shipped
        .lines()
        .find(|l| l.starts_with("CheckResult = "))
        .unwrap();
    let text = shipped.replace(line, "");
    let mut strict = Writer::load(&kyubi_clr::writer::shipped_formats().unwrap(), &text)
        .unwrap()
        .addressed(ADDRESSING, |_| None)
        .unwrap();
    strict.open(kyubi_core::testing::sample_log());
    let batch = strict.messages(&checks).unwrap();
    assert!(batch.items.is_empty() && batch.not_sent.is_empty());
    let (at, why) = batch.refused.unwrap();
    assert_eq!(at, checks[0].id());
    assert!(
        why.contains("CheckResult") && why.contains("not sent"),
        "{why}"
    ); // An addressing whose setting has no value is refused when it is bound, never at a record.
    assert!(
        Writer::selected(None, JSON, &served(&["readable-json@2"]))
            .unwrap()
            .addressed(
                "[readings]\nescape = { keep = \"a-z\", other = \"refuse\" }\ntopic = [{ setting = \"topic\" }]\n[context]\nescape = { keep = \"a-z\", other = \"percent\" }\n",
                |_| None,
            )
            .is_err()
    );
    // Not open: said, never a panic.
    let closed = Writer::selected(None, JSON, &served(&["readable-json@2"])).unwrap();
    assert!(closed.rows(&checks).is_err());
}

/// An output that writes an earlier record again (a republish after a lost session) reads it
/// from the reader a batch left before it, so it reads exactly as it did the first time, and the
/// writer's own reader does not move. A reader of another log is refused.
#[test]
fn an_earlier_record_written_again_from_its_kept_reader_reads_as_the_first_time() {
    let mut writer = Writer::selected(None, JSON, &served(&["readable-json@2"]))
        .unwrap()
        .addressed(ADDRESSING, |_| None)
        .unwrap();
    writer.open(kyubi_core::testing::sample_log());
    let evidence = kyubi_context_contract::testing::evidence();
    let before = writer.reader().unwrap().clone();
    let all = writer.messages(&evidence).unwrap();
    writer.commit(&all);
    // Every record again, from the reader kept before the first: the same bytes.
    let again = writer.messages_from(before.clone(), &evidence).unwrap();
    let bytes = |b: &kyubi_clr::writer::Batch<kyubi_clr::output::EncodedMessage>| {
        b.items
            .iter()
            .map(|(at, m)| (*at, m.bytes().to_vec()))
            .collect::<Vec<_>>()
    };
    assert_eq!(bytes(&all), bytes(&again));
    // From the reader the whole batch left, an earlier reading has no context in force at its
    // position: a recorded loss, which is why the earlier reader is kept.
    let late = writer.messages(&evidence[1..2]).unwrap();
    assert!(!late.items[0].1.losses().is_empty());
    // Another log's reader is refused.
    let other = kyubi_core::LogId::raw(kyubi_core::EdgeId::new("elsewhere").unwrap());
    let foreign = kyubi_clr::output::ReadContext::new(
        other,
        kyubi_adapter_contract::sample_reading::Sources::shipped(),
    );
    assert!(writer.messages_from(foreign, &evidence).is_err());
}

/// A fixed addressing part is the transport's own data, written under its escape rule when
/// the addressing is bound: a part its rule cannot hold is refused then, never at a record.
#[test]
fn a_fixed_part_is_bound_under_the_escape_rule() {
    let addressing = "[readings]\nescape = { keep = \"A-Za-z0-9-_.~\", other = \"percent\" }\n[context]\ntopic = [{ fixed = \"kyubi\" }, { fixed = \"con text\" }, { part = \"site\" }]\nescape = { keep = \"A-Za-z0-9-_.~\", other = \"percent\" }\n";
    let mut writer = Writer::selected(None, JSON, &served(&["readable-json@2"]))
        .unwrap()
        .addressed(addressing, |_| None)
        .unwrap();
    writer.open(kyubi_core::testing::sample_log());
    let evidence = kyubi_context_contract::testing::evidence();
    let batch = writer.messages(&evidence[..1]).unwrap();
    let site = kyubi_core::testing::sample_log().edge.to_string();
    assert_eq!(
        batch.items[0].1.topic(),
        ["kyubi", "con%20text", site.as_str()]
    );
    assert!(
        Writer::selected(None, JSON, &served(&["readable-json@2"]))
            .unwrap()
            .addressed(
                "[readings]\nescape = { keep = \"a-z\", other = \"refuse\" }\ntopic = [{ fixed = \"A B\" }]\n[context]\nescape = { keep = \"a-z\", other = \"percent\" }\n",
                |_| None,
            )
            .is_err()
    );
}

/// A writer that admits only some things writes of each context set only those and what they
/// refer to: an output whose selection leaves a point out never publishes its context.
#[test]
fn an_admitting_writer_writes_only_the_admitted_things_of_a_context_set() {
    let evidence = kyubi_context_contract::testing::evidence();
    let things = |writer: Writer| {
        let mut writer = writer.addressed(ADDRESSING, |_| None).unwrap();
        writer.open(kyubi_core::testing::sample_log());
        let batch = writer.messages(&evidence[..1]).unwrap();
        let body: serde_json::Value = serde_json::from_slice(batch.items[0].1.bytes()).unwrap();
        body["context"]["things"].as_u64().unwrap()
    };
    let writer = || Writer::selected(None, JSON, &served(&["readable-json@2"])).unwrap();
    let all = things(writer());
    assert!(all > 0);
    assert_eq!(things(writer().admitting(Default::default())), 0);
    let point = kyubi_context_contract::testing::channel().id().to_string();
    let one = things(writer().admitting([point].into()));
    assert!(one > 0 && one <= all, "{one} of {all}");
}

/// The shared evidence fixture's context set, then readings of its known point (`values`, in
/// order): the same log every time, so a longer run repeats a shorter one's records exactly.
fn readings_in_context(values: &[kyubi_clr::seal::Typed]) -> Vec<kyubi_core::Envelope> {
    use kyubi_core::{MonoNs, RawReading, Record, RunId, TimestampMs};
    let mut chain = kyubi_core::Chain::new(kyubi_core::testing::sample_log());
    let mut context = kyubi_context_contract::testing::snapshot("approved-a", 1000, "temperature");
    context.transition(None).unwrap();
    let mut out = vec![chain.append(Record::of(&context).unwrap()).unwrap()];
    for (n, value) in values.iter().enumerate() {
        let (encoding, payload) = kyubi_clr::seal::seal(value);
        let at = 1_500 + i64::try_from(n).unwrap();
        let mut channel = kyubi_context_contract::testing::channel();
        channel.encoding = encoding;
        out.push(
            chain
                .append(Record::RawPayload(RawReading {
                    channel,
                    payload,
                    run: RunId::new(1),
                    t_wall: TimestampMs::new(at),
                    t_mono: MonoNs::new(0),
                    t_origin: Some(TimestampMs::new(at)),
                    source_id: None,
                    source_quality: None,
                    late: None,
                }))
                .unwrap(),
        );
    }
    out
}

/// A measuring writer writes each reading's measure (number, label, its source) from what its
/// composition root gave, one lookup by point id; a label the target does not hold yet is one
/// label row beside the first reading of it, under the number given, dated by its sealed time;
/// once the batch is confirmed it is not written again, and a channel without a measure has none.
#[test]
fn a_measuring_writer_writes_each_readings_measure_and_each_new_label_once() {
    use kyubi_clr::measures::{Measured, Measures};
    use kyubi_clr::output::{Cell, Shape};
    use kyubi_clr::seal::Typed;
    use kyubi_context_contract::{ConceptLabel, LabelSource};
    let point = kyubi_context_contract::testing::channel().id().to_string();
    let label = ConceptLabel {
        concept: std::num::NonZeroU32::new(151).unwrap(),
        language: Some("pt".into()),
        text: "Temperatura".into(),
        source: LabelSource::Output,
    };
    let measured = Measured {
        label: label.clone(),
        since_ms: 1_000,
    };
    let key = measured.key();
    let measures = Measures::new(std::collections::BTreeMap::from([(point, measured)])).numbered(
        std::collections::BTreeMap::from([(key, 7)]),
        Measures::version_of([&label]),
    );
    let mut writer = Writer::shipped("readable-row@6")
        .unwrap()
        .measuring(measures);
    writer.open(kyubi_core::testing::sample_log());
    let envelopes = readings_in_context(&[Typed::I64(1), Typed::I64(2)]);
    let cell = |row: &kyubi_clr::output::TypedRow, name: &str| {
        row.cells()
            .iter()
            .find(|c| c.name() == name)
            .unwrap()
            .cell()
            .clone()
    };
    let batch = writer.rows(&envelopes).unwrap();
    let readings: Vec<_> = batch
        .items
        .iter()
        .filter(|(_, r)| r.shape() == Shape::Reading)
        .collect();
    assert_eq!(readings.len(), 2);
    for (_, row) in &readings {
        assert_eq!(cell(row, "measure_concept"), Cell::U64(151));
        assert_eq!(cell(row, "measure_label"), Cell::Text("Temperatura".into()));
        assert_eq!(
            cell(row, "measure_label_source"),
            Cell::Text("output".into())
        );
    }
    let labels: Vec<_> = batch
        .items
        .iter()
        .filter(|(_, r)| r.shape() == Shape::Label)
        .collect();
    assert_eq!(labels.len(), 1, "one label row, beside the first reading");
    let (at, row) = labels[0];
    assert_eq!(*at, readings[0].0);
    assert_eq!(row.table(), "labels");
    assert_eq!(cell(row, "sequence"), Cell::U64(7));
    assert_eq!(cell(row, "language"), Cell::Text("pt".into()));
    assert_eq!(cell(row, "since_ms"), Cell::TimeMs(1_000));
    // Encoded again before confirmation: the same rows. Confirmed: never written again.
    assert_eq!(
        writer.rows(&envelopes).unwrap().items.len(),
        batch.items.len()
    );
    writer.commit(&batch);
    let more = readings_in_context(&[Typed::I64(1), Typed::I64(2), Typed::I64(3)]);
    let after = writer.rows(&more[3..]).unwrap();
    assert_eq!(after.items.len(), 1);
    assert_eq!(after.items[0].1.shape(), Shape::Reading);
    // A writer given no measures writes none: no value, never a loss.
    let mut plain = Writer::shipped("readable-row@6").unwrap();
    plain.open(kyubi_core::testing::sample_log());
    let batch = plain.rows(&envelopes).unwrap();
    assert_eq!(batch.items.len(), 3);
    for (_, row) in &batch.items {
        if row.shape() == Shape::Reading {
            assert!(matches!(cell(row, "measure_concept"), Cell::Null(_)));
            assert!(row.losses().is_empty(), "{:?}", row.losses());
        }
    }
}

/// The plant model's rows are the format's: the profile's metadata cells, every attribute as
/// text, the attributes a reference reaches, and a signature; none for a record that holds no
/// context set, and none for a format that declares no model fields.
#[test]
fn a_context_set_is_written_as_the_formats_model_rows() {
    use kyubi_clr::output::Cell;
    let evidence = kyubi_context_contract::testing::evidence();
    for format in ["readable-row@6", "sql-row@6"] {
        let mut writer = Writer::shipped(format).unwrap();
        writer.open(kyubi_core::testing::sample_log());
        let batch = writer.model(&evidence).unwrap();
        assert!(batch.refused.is_none());
        // One set per context record; the readings hold none.
        assert_eq!(batch.items.len(), 2, "{format}");
        let (_, second) = &batch.items[1];
        assert_eq!(second.version(), "approved-b");
        let point = second
            .current()
            .iter()
            .find(|r| r.entity() == "point")
            .unwrap();
        assert_eq!(
            point.cell("version"),
            Some(&Cell::Text("approved-b".into()))
        );
        assert_eq!(point.cell("valid_from"), Some(&Cell::TimeMs(2000)));
        assert_eq!(
            point.cell("valid_to"),
            Some(&Cell::Null(kyubi_clr::output::ColumnType::TimeMs))
        );
        assert_eq!(point.cell("measure"), Some(&Cell::Text("pressure".into())));
        assert_eq!(
            point.reached("asset.label"),
            Some(&Cell::Text("tank".into()))
        );
        assert!(point.reached("asset.nothing").is_none());
        assert!(matches!(point.cell("signature"), Some(Cell::Text(s)) if s.len() == 64));
        // The first set's meaning of the point closed at 2000, and its removal starts there.
        let closed = second
            .closed()
            .iter()
            .find(|r| r.entity() == "point")
            .unwrap();
        assert_eq!(closed.valid_to(), Some(2000));
        let gone = closed.removed(second.version()).unwrap();
        assert_eq!(gone.valid_from(), 2000);
        assert_eq!(gone.cell("valid_from"), Some(&Cell::TimeMs(2000)));
        assert_eq!(gone.cell("version"), Some(&Cell::Text("approved-b".into())));
        assert!(
            point.removed("x").is_none(),
            "a meaning that holds has no removal"
        );
    }
    // A format with no model fields writes none.
    let mut json = Writer::shipped("readable-json@2").unwrap();
    json.open(kyubi_core::testing::sample_log());
    let none = json.model(&evidence).unwrap();
    assert!(none.items.is_empty(), "a JSON format writes no model rows");
}
