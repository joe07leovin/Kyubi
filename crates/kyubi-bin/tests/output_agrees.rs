//! Every non-SQL output writes what its edge schema says (hole 47). Each case runs the package's
//! own encoder on sealed readings, the contract proposed the way set-up proposes it (the card's
//! edge schema, `Contract::propose`, the collector's `mapped_lines`), reads the bytes back in the
//! target's own terms (JSON, line protocol, a Parquet file schema, Sparkplug datatypes) and
//! compares field by field with `kyubi_output_mapping::agree`. Never the schema against itself.
//! It lives in kyubi-bin because only the composed program may reach both an output package and
//! the mapping engine (the architecture guard).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kyubi_output_mapping::{Central, Contract, EdgeSchema, Target, agree};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The card's edge schema and the lines set-up signs for it.
fn signed(
    connector: &str,
) -> (
    EdgeSchema,
    Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
) {
    let central = Central::shipped().unwrap();
    let (library, settings) = kyubi_collector::output_contracts::library().unwrap();
    let card = std::fs::read_to_string(repo().join("connectors").join(connector).join("card.toml"))
        .unwrap();
    let target = Target::of_card(&card, &central, &library)
        .unwrap()
        .unwrap_or_else(|| panic!("{connector}'s card has a target"));
    let schema = library.get(&target.edge_schema).unwrap().clone();
    let contract = Contract::propose("agrees", &schema, &central, None)
        .clear_of(&std::collections::BTreeMap::new(), &settings);
    let lines = kyubi_collector::output_contracts::mapped_lines(&contract, &schema);
    (schema, lines)
}

/// The readings layout a set-up's default selects (`layout` setting).
fn readings_layout(
    defaults: &kyubi_adapter_contract::connection_setup::SetupAdapter,
) -> kyubi_sql_sink::layout::Layout {
    let draft = kyubi_adapter_contract::connection_setup::SetupDraft {
        adapter: defaults.id.clone(),
        values: defaults
            .fields
            .iter()
            .map(|f| (f.id.clone(), f.default.clone().unwrap_or_default()))
            .collect(),
    };
    kyubi_sql_sink::layout::Layout::selected(&draft).unwrap()
}

/// Sealed readings (and the plant model records around them) the encoders are run on.
fn readings() -> Vec<kyubi_core::Envelope> {
    kyubi_context_contract::testing::evidence()
        .into_iter()
        .filter(|e| matches!(e.record(), kyubi_core::Record::RawPayload(_)))
        .collect()
}

fn assert_agrees(output: &str, schema: &EdgeSchema, found: &agree::Found) {
    let wrong = agree::check(schema, found);
    assert!(
        wrong.is_empty(),
        "{output} ({} v{}) writes something else than its edge schema says:\n{}\nwritten: {found:?}",
        schema.id,
        schema.version,
        wrong
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
    // Something of the schema was written at all: an empty match proves nothing.
    assert!(
        schema.field.iter().any(|f| found.contains_key(&f.name)),
        "{output}: none of {}'s fields is in what it wrote: {found:?}",
        schema.id
    );
}

#[test]
fn the_webhook_posts_the_body_its_edge_schema_describes() {
    let (schema, lines) = signed("native-webhook");
    let layout = kyubi_sql_sink::mapped::apply(
        &readings_layout(&native_webhook::DOCUMENTS.declaration().unwrap()),
        &lines,
    )
    .unwrap();
    let log = kyubi_core::testing::sample_log();
    for envelope in readings() {
        let body = native_webhook::body(&layout, &log, Some("Site"), &envelope).unwrap();
        assert_agrees("webhook", &schema, &agree::json(&body));
    }
}

#[test]
fn kafka_sends_the_body_its_edge_schema_describes_with_the_sealed_record_in_headers() {
    let (schema, lines) = signed("native-kafka");
    let layout = kyubi_sql_sink::mapped::apply(
        &readings_layout(&kyubi_kafka::declaration().unwrap()),
        &lines,
    )
    .unwrap();
    let log = kyubi_core::testing::sample_log();
    for envelope in readings() {
        let m = kyubi_kafka::reading(&layout, &log, Some("Site"), "evidence", &envelope).unwrap();
        let body: serde_json::Value = serde_json::from_slice(&m.body).unwrap();
        assert_agrees("kafka", &schema, &agree::json(&body));
        assert_eq!(m.position, envelope.id().get());
        assert_eq!(m.hash, envelope.hash().to_string());
        let kyubi_core::Record::RawPayload(raw) = envelope.record() else {
            unreachable!()
        };
        assert_eq!(m.key, raw.channel.id().to_string(), "keyed by point");
    }
}
