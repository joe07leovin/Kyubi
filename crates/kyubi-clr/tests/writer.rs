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
    let rows = served(&["readable-row@3"]);
    assert!(refused("readable-row@3", JSON, &rows).contains("this output sends"));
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
