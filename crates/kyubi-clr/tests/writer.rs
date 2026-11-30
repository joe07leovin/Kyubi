//! One output's writer (hole 60): a format is chosen only among what the output serves, at its
//! own version and family; a batch reads on a copy of the reader, so a retried batch reads as
//! it did the first time; the one emitted-fields answer.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_sink::MappedLine;
use kyubi_clr::writer::Writer;

const JSON: &str = "family = \"json\"\n";

fn served(formats: &[&str]) -> Vec<String> {
    formats.iter().map(|f| (*f).to_owned()).collect()
}

#[test]
fn a_format_is_written_only_as_served_at_its_own_version_and_family() {
    let serves = served(&["readable-json@1"]);
    assert_eq!(
        Writer::selected(None, JSON, &serves)
            .unwrap()
            .profile()
            .cite(),
        "readable-json@1"
    );
    let refused = |format: &str, accepted: &str, serves: &[String]| {
        Writer::selected(Some(format), accepted, serves).unwrap_err()
    };
    assert!(refused("readable-row@1", JSON, &serves).contains("does not write format"));
    // Served, but this build has another version: refused, never written in its place.
    let wrong = served(&["readable-json@2"]);
    assert!(refused("readable-json@2", JSON, &wrong).contains("is not here"));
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
    let writer = Writer::selected(None, JSON, &served(&["readable-json@1"])).unwrap();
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
    let mut writer = Writer::selected(None, JSON, &served(&["readable-json@1"]))
        .unwrap()
        .addressed(
            "[readings]\nescape = { rule = \"rest_path\" }\n[context]\nescape = { rule = \"rest_path\" }\n",
            |_| None,
        )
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
fn records_the_format_does_not_carry_are_skipped_and_a_refused_one_stops_the_batch() {
    let mut writer = Writer::selected(None, JSON, &served(&["readable-json@1"]))
        .unwrap()
        .addressed(
            "[readings]\nescape = { rule = \"rest_path\" }\n[context]\nescape = { rule = \"rest_path\" }\n",
            |_| None,
        )
        .unwrap();
    writer.open(kyubi_core::testing::sample_log());
    let checks = kyubi_core::testing::sealed_chain(&kyubi_core::testing::sample_log(), 3);
    let batch = writer.messages(&checks).unwrap();
    assert!(batch.items.is_empty() && batch.refused.is_none());
    assert_eq!(batch.skipped, 3);
    // An addressing whose setting has no value is refused when it is bound, never at a record.
    assert!(
        Writer::selected(None, JSON, &served(&["readable-json@1"]))
            .unwrap()
            .addressed(
                "[readings]\nescape = { rule = \"kafka_topic\", max_bytes = 249 }\ntopic = [{ setting = \"topic\" }]\n[context]\nescape = { rule = \"rest_path\" }\n",
                |_| None,
            )
            .is_err()
    );
    // Not open: said, never a panic.
    let closed = Writer::selected(None, JSON, &served(&["readable-json@1"])).unwrap();
    assert!(closed.rows(&checks).is_err());
}
