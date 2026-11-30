//! Byte-level contracts captured from main before the context migration.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_context::{
    RawMappingRow,
    schema_pack::{Catalog, Engine, Selection},
};
use kyubi_context_contract::context::ContextResolver;
use kyubi_core::*;
use kyubi_mqtt::*;
use kyubi_payload::MappingVersion;
use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::Arc,
};
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(root().join("testdata/context-010").join(name)).unwrap()
}
fn engine() -> Engine {
    Catalog::load(
        &root().join("context/schema"),
        NonZeroUsize::new(1000000).unwrap(),
    )
    .unwrap()
    .select(&Selection {
        packs: vec!["isa95".into()],
        defaults: BTreeMap::from([("enterprise".into(), "gis".into())]),
        ..Default::default()
    })
    .unwrap()
    .with_naming(schema_fixture::naming())
}
fn row() -> RawMappingRow {
    RawMappingRow {
        row: 1,
        device: "fixture".into(),
        address: "temperature".into(),
        tag_name: "temperature".into(),
        equipment: "tk-201".into(),
        signal: "level".into(),
        uom: "m".into(),
        status: "confirmed".into(),
        ..Default::default()
    }
    .with_cells([
        ("site", "pbg".into()),
        ("area", "salts".into()),
        ("unit", "u200".into()),
    ])
}
fn channel() -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("fixture").unwrap(),
        address: ChannelAddress::new("temperature").unwrap(),
        adapter: "fixture".into(),
        encoding: PayloadEncoding::F64Be,
    }
}
#[test]
fn selected_pack_preserves_csv_workbook_topics_and_birth_bytes() {
    let engine = engine();
    let row = row();
    let channel = channel();
    let current = engine.mapping_schema().unwrap();
    let mut with_sort = row.clone();
    with_sort.set_cell("signal_sort", "setpoint".into());
    let csv =
        kyubi_mapping_csv::write_mapping_with(&current, std::slice::from_ref(&with_sort)).unwrap();
    let csv_rows = kyubi_mapping_csv::read_mapping_with(&current, &csv).unwrap();
    let workbook = kyubi_mapping_xlsx::write_workbook(
        &current,
        &kyubi_mapping_xlsx::WorkbookData {
            rows: vec![with_sort.clone()],
            ..Default::default()
        },
        &Default::default(),
    )
    .unwrap();
    let workbook_rows = kyubi_mapping_xlsx::read_workbook(&current, &workbook)
        .unwrap()
        .rows;
    for recovered in [csv_rows, workbook_rows] {
        for column in current.flat_columns() {
            assert_eq!(
                recovered[0].cell(&column.name),
                with_sort.cell(&column.name),
                "{}",
                column.name
            );
        }
    }
    // Compare the historical capture after projecting only the newly added column out.
    // The current schema's full row, including sort, is checked above.
    let mut historical = engine.clone();
    historical
        .pack
        .columns
        .retain(|column| column.name != "signal_sort");
    historical
        .pack
        .edit_fields
        .retain(|field| field != "signal_sort");
    // ISA-95's process unit became optional after this capture (1067efe7: names like
    // AREA3/DEV1/PV carry none; only ISA-88's batch units require it), so the workbook no longer
    // marks it required. The capture still holds for everything else: project that change out too.
    for column in historical
        .pack
        .columns
        .iter_mut()
        .filter(|column| column.name == "unit")
    {
        if !column.required_for.iter().any(|pack| pack == "isa95") {
            column.required_for.insert(0, "isa95".into());
        }
    }
    let schema = historical.mapping_schema().unwrap();
    assert_eq!(
        kyubi_mapping_csv::write_mapping_with(&schema, std::slice::from_ref(&row)).unwrap(),
        fixture("mapping.csv")
    );
    let properties = String::from_utf8(fixture("workbook-properties.xml")).unwrap();
    let timestamp = properties
        .split("<dcterms:created xsi:type=\"dcterms:W3CDTF\">")
        .nth(1)
        .unwrap()
        .split('<')
        .next()
        .unwrap();
    let properties = rust_xlsxwriter::DocProperties::new()
        .set_creation_datetime(&rust_xlsxwriter::ExcelDateTime::parse_from_str(timestamp).unwrap());
    let workbook = kyubi_mapping_xlsx::write_workbook_with_properties(
        &schema,
        &kyubi_mapping_xlsx::WorkbookData {
            rows: vec![row.clone()],
            ..Default::default()
        },
        &Default::default(),
        Default::default(),
        Some(&properties),
    )
    .unwrap();
    assert!(
        workbook == fixture("mapping.xlsx"),
        "workbook differs from pre-change bytes"
    );
    let mappings =
        kyubi_context::context_mapping::check(&engine, std::slice::from_ref(&channel), &[row])
            .unwrap();
    let point = PointPath::mapped(mappings[0].path.clone().unwrap());
    let map = TopicMap::build(TopicTree::default(), [(channel.id(), point.clone())]).unwrap();
    assert_eq!(
        format!(
            "{}\n{}\n{}\n",
            map.state(&channel.id()).unwrap(),
            map.tree().recovery(&point),
            map.tree().equipment_meta(&point).unwrap()
        )
        .as_bytes(),
        fixture("topics.txt")
    );
    // The live topic a reading is published on, through the JSON output's own projection (its
    // body the CLR writer's), is byte for byte the topic main published it on.
    assert_eq!(
        format!("{}\n", published_topic(map, &channel)).as_bytes(),
        fixture("topics.txt")
            .split_inclusive(|b| *b == b'\n')
            .next()
            .unwrap()
    );
    let map = SparkplugMap::build(
        SparkplugId::new("gis").unwrap(),
        SparkplugId::new("edge01").unwrap(),
        [SparkplugPoint {
            channel: channel.id(),
            point,
            encoding: channel.encoding,
            unit: Some(UnitOfMeasure::new("m").unwrap()),
        }],
    )
    .unwrap();
    let mut face = SparkplugFace::new(
        testing::sample_log(),
        map,
        Some(MappingVersion::new(2)),
        kyubi_mqtt::package::sparkplug_writer(None).unwrap(),
    );
    let births = face.birth(BdSeq::new(0), TimestampMs::new(1000));
    assert_eq!(births.len(), 2);
    for (index, message) in births.into_iter().enumerate() {
        assert_eq!(
            message.topic.as_bytes(),
            fixture(&format!("birth-{index}.topic"))
        );
        assert_eq!(
            sparkplug_proto::encode(&message.payload),
            fixture(&format!("birth-{index}.bin"))
        );
    }
}
#[tokio::test]
async fn old_sealed_records_reopen_from_a_real_disposable_wal() {
    let source: Vec<_> = (1..=3)
        .map(|i| Envelope::decode(&fixture(&format!("sealed-{i}.bin"))).unwrap())
        .collect();
    assert_eq!(source, testing::sealed_chain(&testing::sample_log(), 3));
    let dir = tempfile::tempdir().unwrap();
    let config = kyubi_wal::WalConfig::builder(
        dir.path(),
        testing::sample_log(),
        kyubi_wal::LogMode::Import,
        Arc::new(testing::RecordingAlarms::new()),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut writer = kyubi_wal::WalWriter::<kyubi_wal::Importing>::open(config.clone())
        .await
        .unwrap();
    writer.import(source.clone()).await.unwrap();
    writer.close().await.unwrap();
    let writer = kyubi_wal::WalWriter::<kyubi_wal::Importing>::open(config)
        .await
        .unwrap();
    assert_eq!(testing::replay_all(&writer, SeqId::FIRST).await, source);
    writer.close().await.unwrap();
}
#[test]
fn no_schema_retains_exact_raw_identity_and_supports_both_publishers() {
    let engine = Engine::empty(NonZeroUsize::new(1000000).unwrap());
    let raw = "ns=2;s=raw/+/#/ä";
    let context = engine
        .resolve(&BTreeMap::from([("device".into(), "fixture".into())]), raw)
        .unwrap();
    assert_eq!(
        context.path,
        kyubi_context_contract::context::Path::Raw(raw.into())
    );
    let point = PointPath::mapped(context);
    let channel = channel();
    let topics = TopicMap::build(TopicTree::default(), [(channel.id(), point.clone())]).unwrap();
    let topic = topics.state(&channel.id()).unwrap();
    assert!(!topic.as_str().contains(['+', '#']));
    assert!(topic.as_str().contains("%2B%2F%23"));
    // The raw address as one level, every byte outside RFC 3986's unreserved set percent-encoded
    // (the rule MQTT topics were always written by, now the transport's addressing data).
    assert!(
        topic
            .as_str()
            .contains("/ns%3D2%3Bs%3Draw%2F%2B%2F%23%2F%C3%A4/"),
        "{topic}"
    );
    assert_eq!(published_topic(topics, &channel), topic.as_str());
    let map = SparkplugMap::build(
        SparkplugId::new("group").unwrap(),
        SparkplugId::new("node").unwrap(),
        [SparkplugPoint {
            channel: channel.id(),
            point,
            encoding: channel.encoding,
            unit: None,
        }],
    )
    .unwrap();
    assert!(
        !SparkplugFace::new(
            testing::sample_log(),
            map,
            None,
            kyubi_mqtt::package::sparkplug_writer(None).unwrap(),
        )
            .birth(BdSeq::new(0), TimestampMs::new(1))
            .is_empty()
    );
}

/// The topic the JSON output publishes a sealed reading of `channel` on, through its projection.
fn published_topic(map: TopicMap, channel: &SourceChannel) -> String {
    let mut chain = Chain::new(testing::sample_log());
    let reading = chain
        .append(Record::RawPayload(RawReading {
            channel: channel.clone(),
            payload: Payload::from(2.5f64.to_be_bytes().to_vec()),
            run: RunId::new(1),
            t_wall: TimestampMs::new(2),
            t_mono: MonoNs::new(0),
            t_origin: Some(TimestampMs::new(1)),
            source_id: None,
            source_quality: None,
            late: None,
        }))
        .unwrap();
    let mut projection = KokonoeProjection::new(
        testing::sample_log(),
        map,
        kyubi_mqtt::package::json_writer(None).unwrap(),
    );
    match projection.project(&reading) {
        Projection::Publish(p) => {
            let body: serde_json::Value = serde_json::from_slice(p.message.bytes()).unwrap();
            assert_eq!(body["readable"]["value"], 2.5);
            p.topic.as_str().to_owned()
        }
        other => panic!("{other:?}"),
    }
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
