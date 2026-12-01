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

/// A JSON body read as deep as the shipped settings say (`json_depth`).
fn json(body: &serde_json::Value) -> agree::Found {
    agree::json(
        body,
        kyubi_output_mapping::Settings::shipped()
            .unwrap()
            .json_depth,
    )
}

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

/// Sealed readings the encoders are run on: one per value type (signed, unsigned, floating,
/// flag, text), each with a source quality, on channels of their own.
fn readings() -> Vec<kyubi_core::Envelope> {
    use kyubi_core::{
        ChannelAddress, DeviceId, MonoNs, PayloadEncoding, QualityClass, RawReading, Record, RunId,
        SourceChannel, SourceQuality, TimestampMs,
    };
    let mut chain = kyubi_core::Chain::new(kyubi_core::testing::sample_log());
    [
        (
            "signed",
            PayloadEncoding::I64Be,
            (-7i64).to_be_bytes().to_vec(),
            QualityClass::Good,
        ),
        (
            "unsigned",
            PayloadEncoding::U32Be,
            7u32.to_be_bytes().to_vec(),
            QualityClass::Good,
        ),
        (
            "floating",
            PayloadEncoding::F64Be,
            2.5f64.to_be_bytes().to_vec(),
            QualityClass::Uncertain,
        ),
        ("flag", PayloadEncoding::Bool, vec![1], QualityClass::Good),
        (
            "text",
            PayloadEncoding::Utf8,
            b"open".to_vec(),
            QualityClass::Bad,
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(n, (address, encoding, payload, class))| {
        let at = 1_700_000_000_000 + i64::try_from(n).unwrap();
        chain
            .append(Record::RawPayload(RawReading {
                channel: SourceChannel {
                    device: DeviceId::new("plc").unwrap(),
                    adapter: "fixture".into(),
                    address: ChannelAddress::new(address).unwrap(),
                    encoding,
                },
                payload: payload.into(),
                run: RunId::new(1),
                t_wall: TimestampMs::new(at + 5),
                t_mono: MonoNs::new(0),
                t_origin: Some(TimestampMs::new(at)),
                source_id: None,
                source_quality: Some(SourceQuality {
                    class,
                    native: Some(192),
                }),
                late: None,
            }))
            .unwrap()
    })
    .collect()
}

/// Every field each output wrote, over all its records.
static WRITTEN: std::sync::Mutex<
    std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// One record as written: its types agree with the edge schema (a required field present, each
/// written field of the type the schema says it describes as).
/// The central type a reading's own value has: its channel's encoding.
fn value_type(envelope: &kyubi_core::Envelope) -> &'static str {
    use kyubi_core::PayloadEncoding as E;
    let kyubi_core::Record::RawPayload(r) = envelope.record() else {
        return "text";
    };
    match r.channel.encoding {
        E::I8 | E::I16Be | E::I32Be | E::I64Be | E::U8 | E::U16Be | E::U32Be | E::U64Be => {
            "integer"
        }
        E::F32Be | E::F64Be => "number",
        E::Bool => "flag",
        _ => "text",
    }
}

fn assert_agrees(output: &str, schema: &EdgeSchema, found: &agree::Found) {
    assert_record(output, schema, found, &agree::Found::new());
}

/// [`assert_agrees`], with `own`: the type a field must have for this record (a value).
fn assert_record(output: &str, schema: &EdgeSchema, found: &agree::Found, own: &agree::Found) {
    WRITTEN
        .lock()
        .unwrap()
        .entry(output.to_owned())
        .or_default()
        .extend(found.keys().cloned());
    let wrong = agree::check_record(schema, found, own);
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
}

/// Over all its records, the fields `schema` promises that `output` never wrote are exactly
/// `expected`: each one a known gap named where it is pinned, never a silent one.
fn assert_never(output: &str, schema: &EdgeSchema, expected: &[&str]) {
    let written = WRITTEN
        .lock()
        .unwrap()
        .get(output)
        .cloned()
        .unwrap_or_default();
    assert_eq!(
        agree::never(schema, &written),
        expected,
        "{output} ({}): promised fields it never writes",
        schema.id
    );
}

/// Describe and writer cannot drift, both ways: what the one answer says a body holds
/// (`emitted`, the field paths) is what the encoded bodies hold (`held`: every emitted field is in
/// a body; every body field the edge schema names in a container is emitted), and the package's
/// own describe answer (`answered`) is exactly the signed lines the body holds (a line whose field
/// is emitted, or a field outside any container the body holds), nothing more and nothing less.
fn assert_tied(
    output: &str,
    schema: &EdgeSchema,
    lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
    emitted: &std::collections::BTreeSet<String>,
    held: &std::collections::BTreeSet<String>,
    answered: &[kyubi_adapter_contract::adapter_sink::DescribedField],
) {
    use std::collections::BTreeSet;
    let paths: BTreeSet<&str> = emitted.iter().map(String::as_str).collect();
    let held: BTreeSet<&str> = held.iter().map(String::as_str).collect();
    assert!(
        paths.is_subset(&held),
        "{output}: emitted names fields no body holds: {:?}",
        paths.difference(&held).collect::<Vec<_>>()
    );
    let named: BTreeSet<&str> = held
        .iter()
        .copied()
        .filter(|k| k.contains('.') && schema.field(k).is_some())
        .collect();
    assert!(
        named.is_subset(&paths),
        "{output}: bodies hold mapped fields emitted does not name: {:?}",
        named.difference(&paths).collect::<Vec<_>>()
    );
    let answered: Vec<&str> = answered.iter().map(|f| f.name.as_str()).collect();
    let unique: BTreeSet<&str> = answered.iter().copied().collect();
    assert_eq!(
        unique.len(),
        answered.len(),
        "{output}: a field answered twice"
    );
    let expected: BTreeSet<&str> = lines
        .iter()
        .filter(|l| {
            if l.field.contains('.') {
                emitted.contains(&l.field)
            } else {
                held.contains(l.field.as_str())
            }
        })
        .map(|l| l.field.as_str())
        .collect();
    assert!(
        !expected.is_empty(),
        "{output}: the signed lines shape a body holding nothing"
    );
    assert_eq!(
        unique, expected,
        "{output}: describe answers exactly what the body holds"
    );
}

/// The field paths a body written under `writer`'s profile holds for a reading: the one answer
/// (`Compiled::emitted`), as describe reads it.
fn emitted(writer: &kyubi_clr::writer::Writer) -> std::collections::BTreeSet<String> {
    writer
        .profile()
        .emitted(kyubi_clr::output::Shape::Reading)
        .map(str::to_owned)
        .collect()
}

/// The records the message outputs are run on: the context fixture (two context sets, readings
/// that resolve against them and one that does not) and one reading per value type.
fn records() -> Vec<kyubi_core::Envelope> {
    let mut chain = kyubi_core::Chain::new(kyubi_core::testing::sample_log());
    kyubi_context_contract::testing::evidence()
        .iter()
        .map(|e| e.record().clone())
        .chain(readings().iter().map(|e| e.record().clone()))
        .map(|r| chain.append(r).unwrap())
        .collect()
}

/// One message body as written: its types agree with the edge schema, the value in its own
/// reading's type.
fn assert_body(
    output: &str,
    schema: &EdgeSchema,
    body: &serde_json::Value,
    envelope: &kyubi_core::Envelope,
) {
    let found = json(body);
    let mut own = agree::Found::new();
    if found.contains_key("readable.value") {
        let kind = match envelope.record() {
            kyubi_core::Record::RawPayload(_) => value_type(envelope),
            _ => "text",
        };
        own.insert("readable.value".into(), kind.into());
    }
    assert_record(output, schema, &found, &own);
}

/// The containers the host asks about for `lines`, as it asks before a batch.
fn containers(lines: &[kyubi_adapter_contract::adapter_sink::MappedLine]) -> Vec<String> {
    lines
        .iter()
        .filter_map(|l| l.field.split_once('.').map(|(c, _)| c.to_owned()))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// A delivery token, as the host resolves one.
fn token() -> kyubi_credentials::CredentialValues {
    let mut credentials = kyubi_credentials::CredentialValues::new();
    credentials.insert(
        "token".into(),
        kyubi_credentials::SecretValue::new(
            "secret-token".into(),
            std::num::NonZeroUsize::new(64).unwrap(),
        )
        .unwrap(),
    );
    credentials
}

#[tokio::test]
async fn the_webhook_posts_the_body_its_edge_schema_describes() {
    let (schema, lines) = signed("native-webhook");
    let log = kyubi_core::testing::sample_log();
    let mut settings = native_webhook::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings
        .values
        .insert("endpoint".into(), "http://127.0.0.1:9/in".into());
    settings.values.insert("schema".into(), String::new());
    // The package's own writer, as its delivery builds it.
    let mut writer = native_webhook::writer(&settings).unwrap();
    writer.open(log.clone());
    let envelopes = records();
    let batch = writer.messages(&envelopes).unwrap();
    assert!(batch.refused.is_none());
    let mut held = std::collections::BTreeSet::new();
    for (at, m) in &batch.items {
        let body: serde_json::Value = serde_json::from_slice(m.bytes()).unwrap();
        if body.get("readable").is_none() {
            continue;
        }
        let envelope = &envelopes[usize::try_from(at.get() - 1).unwrap()];
        held.extend(json(&body).into_keys());
        assert_body("webhook", &schema, &body, envelope);
    }
    // The package's own describe, with no receiver schema named (its body is its own), asked
    // as the host asks before a batch.
    use kyubi_sink_process::server::Backend;
    let mut native = native_webhook::Native::default();
    native
        .open(log.clone(), settings, Vec::new(), token())
        .await
        .unwrap();
    native.lines(lines.clone());
    let answered = native.describe(containers(&lines)).await.unwrap();
    assert_tied(
        "webhook",
        &schema,
        &lines,
        &emitted(&writer),
        &held,
        &answered,
    );
    // Every field the schema maps from a central part is written by some record.
    assert_never("webhook", &schema, &[]);
}

/// Kafka through the real Deliver path: its own dispatch loop takes the host's Open, Deliver
/// (envelopes, contract and lines, as the host sends them), Describe and Close, its producer
/// sends to a loopback broker, and an independent consumer reads back what landed.
#[tokio::test]
async fn kafka_sends_the_body_its_edge_schema_describes_with_the_sealed_record_in_headers() {
    use kyubi_adapter_contract::adapter_sink::{
        Operation, Outcome, Reply, Request, VERSION, opened_of, to_delivery,
    };
    let (schema, lines) = signed("native-kafka");
    assert!(!lines.is_empty());
    let stream = kyubi_sink_context::publication::Layout::load("layout.toml")
        .unwrap()
        .stream;
    let cluster = kyubi_kafka::testing::Loopback::new(&["evidence", &stream]);
    let declaration = kyubi_kafka::declaration().unwrap();
    let mut settings = kyubi_adapter_contract::connection_setup::SetupDraft {
        adapter: declaration.id.clone(),
        values: declaration
            .fields
            .iter()
            .map(|f| (f.id.clone(), f.default.clone().unwrap_or_default()))
            .collect(),
    };
    settings.values.extend([
        ("brokers".into(), cluster.brokers().to_owned()),
        ("topic".into(), "evidence".into()),
        ("security_protocol".into(), "plaintext".into()),
    ]);
    let log = kyubi_core::testing::sample_log();
    let envelopes = records();
    let (sealed, old_layouts) = to_delivery(&envelopes);
    let frame = |request_id: u64, operation: Operation| {
        let mut value = serde_json::to_value(Request {
            version: VERSION,
            request_id,
            operation,
        })
        .unwrap();
        if request_id == 1 {
            value["operation"]["credentials"] = serde_json::json!({});
        }
        let mut bytes = serde_json::to_vec(&value).unwrap();
        bytes.push(b'\n');
        bytes
    };
    let input = [
        frame(
            1,
            Operation::Open {
                log: log.to_string(),
                settings: settings.clone(),
                mappings: Vec::new(),
                holds: false,
            },
        ),
        frame(
            2,
            Operation::Deliver {
                envelopes: sealed,
                window: None,
                old_layouts,
                opened: opened_of(&envelopes),
                contract: Some("agrees@1".into()),
                lines: lines.clone(),
                in_force: None,
            },
        ),
        // As the host asks before a batch: the containers the contract maps, with its lines.
        frame(
            3,
            Operation::Describe {
                only: containers(&lines),
                lines: lines.clone(),
            },
        ),
        frame(4, Operation::Close {}),
    ]
    .concat();
    let policy = kyubi_kafka::policy().unwrap();
    let mut producer = kyubi_kafka::Producer::new(policy.clone());
    let mut output = Vec::new();
    kyubi_sink_process::server::serve(input.as_slice(), &mut output, &mut producer, policy)
        .await
        .unwrap();
    let replies: Vec<Reply> = output
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice(l).unwrap())
        .collect();
    assert!(
        matches!(replies[1].outcome, Outcome::Delivered { through, .. } if through == envelopes.last().unwrap().id().get()),
        "{:?}",
        replies[1].outcome
    );
    let Outcome::Described { fields: described } = &replies[2].outcome else {
        panic!("{:?}", replies[2].outcome)
    };
    let readings: Vec<&kyubi_core::Envelope> = envelopes
        .iter()
        .filter(|e| matches!(e.record(), kyubi_core::Record::RawPayload(_)))
        .collect();
    let landed = cluster.read("evidence", std::time::Duration::from_secs(10));
    assert_eq!(landed.len(), readings.len(), "one message per reading");
    for (m, envelope) in landed.iter().zip(&readings) {
        let body: serde_json::Value = serde_json::from_slice(&m.body).unwrap();
        assert_body("kafka", &schema, &body, envelope);
        assert_eq!(m.headers["kyubi-position"], envelope.id().get().to_string());
        assert_eq!(m.headers["kyubi-hash"], envelope.hash().to_string());
        assert_eq!(m.headers["kyubi-log"], log.to_string());
        assert_eq!(m.headers["kyubi-log-genesis"], log.genesis().to_string());
        assert_eq!(m.headers["kyubi-contract"], "agrees@1");
        assert_eq!(body["contract"], "agrees");
        let kyubi_core::Record::RawPayload(raw) = envelope.record() else {
            unreachable!()
        };
        assert_eq!(
            m.key,
            raw.channel.id().to_string().into_bytes(),
            "keyed by point"
        );
        assert_eq!(m.headers["kyubi-format"], "readable-json@2");
    }
    let context = cluster.read(&stream, std::time::Duration::from_secs(10));
    assert_eq!(context.len(), 2, "one message per context set");
    let held: std::collections::BTreeSet<String> = landed
        .iter()
        .flat_map(|m| json(&serde_json::from_slice(&m.body).unwrap()).into_keys())
        .collect();
    let writer = kyubi_kafka::writer(&settings, &stream).unwrap();
    assert_tied(
        "kafka",
        &schema,
        &lines,
        &emitted(&writer),
        &held,
        described,
    );
    // Every field the schema maps from a central part is written by some record.
    assert_never("kafka", &schema, &[]);
}

/// InfluxDB through its own writer: each record is the CLR writer's typed row as the line
/// protocol's write side writes it, read back by the line protocol's own reader against the
/// edge schema (a reading's point; gaps and context sets go to their own measurements); describe
/// and the writer cannot drift.
#[tokio::test]
async fn influxdb_writes_the_line_protocol_its_edge_schema_describes() {
    let (schema, lines) = signed("native-influxdb");
    let log = kyubi_core::testing::sample_log();
    let mut settings = native_influxdb::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    // The package's own writer, as its delivery builds it, under a signed contract.
    let mut writer = native_influxdb::writer(&settings).unwrap();
    writer.open(log.clone());
    writer.contract(Some("agrees@1"));
    // The message outputs' records, and a reading of each kind the other columns take (a
    // 64-bit unsigned value, bytes), so every column of a reading's point is written.
    let mut chain = kyubi_core::Chain::new(log.clone());
    let envelopes: Vec<_> = records()
        .iter()
        .map(|e| e.record().clone())
        .chain(
            [
                kyubi_clr::seal::Typed::U64(u64::MAX),
                kyubi_clr::seal::Typed::Bytes(vec![0, 255]),
            ]
            .iter()
            .flat_map(|v| kyubi_clr::writer::matrix::readings(&log, std::slice::from_ref(v)))
            .map(|e| e.record().clone()),
        )
        .map(|r| chain.append(r).unwrap())
        .collect();
    let batch = writer.rows(&envelopes).unwrap();
    assert!(batch.refused.is_none(), "{:?}", batch.refused);
    let readings = writer.profile().profile().tables.clone().unwrap().readings;
    let mut held = std::collections::BTreeSet::new();
    for (_, row) in &batch.items {
        let text = kyubi_clr::influx_line::write(row).unwrap();
        let line = kyubi_clr::influx_line::parse(text.strip_suffix('\n').unwrap())
            .unwrap()
            .unwrap();
        // The readings' own measurement is the point the edge schema describes; gaps and
        // context sets are points of their own measurements.
        if line.measurement != readings {
            continue;
        }
        let found = line_protocol(&line, &writer);
        held.extend(found.keys().cloned());
        assert_agrees("influxdb", &schema, &found);
    }
    // The package's own describe against a bucket stand-in (the bucket is there and holds no
    // key yet): which keys it answers depends only on what the point holds.
    use kyubi_sink_process::server::Backend;
    settings.values.insert(
        "endpoint".into(),
        format!("http://{}/", empty_bucket().await),
    );
    let mut native = native_influxdb::Native::default();
    native
        .open(log.clone(), settings, Vec::new(), token())
        .await
        .unwrap();
    native.lines(lines.clone());
    let answered = native.describe(containers(&lines)).await.unwrap();
    assert_tied(
        "influxdb",
        &schema,
        &lines,
        &emitted(&writer),
        &held,
        &answered,
    );
    // Every field the schema maps from a central part is written by some record.
    assert_never("influxdb", &schema, &[]);
}

/// A local InfluxDB stand-in for one bucket (`evidence`) that holds no tag or field key yet:
/// the bucket list names it, and each Flux question about keys is answered with none.
async fn empty_bucket() -> std::net::SocketAddr {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                let text = loop {
                    let n = socket.read(&mut buf).await.unwrap();
                    request.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&request).to_string();
                    let Some(end) = text.find("\r\n\r\n") else {
                        if n == 0 {
                            break text;
                        }
                        continue;
                    };
                    let length = text[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if request.len() >= end + 4 + length || n == 0 {
                        break text;
                    }
                };
                let body = if text.starts_with("GET /api/v2/buckets") {
                    r#"{"buckets":[{"name":"evidence"}]}"#.to_owned()
                } else if text.contains("measurementTagKeys") {
                    ",result,table,_value\r\n".to_owned()
                } else {
                    ",result,table,_field,_value\r\n".to_owned()
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(reply.as_bytes()).await.unwrap();
            });
        }
    });
    at
}

/// One line of InfluxDB line protocol read in its own terms, by its own reader: tags are text;
/// a field is integer (signed or unsigned), a number, a flag or text, as its type says; the
/// timestamp is whole milliseconds, under the name of the row's time column. The audit set the
/// line carries is the record's identity, not a field of the point.
fn line_protocol(
    line: &kyubi_clr::influx_line::Line,
    writer: &kyubi_clr::writer::Writer,
) -> agree::Found {
    let audit = |name: &str| name.starts_with("kyubi-");
    let mut found = agree::Found::new();
    for tag in line.tags.keys().filter(|t| !audit(t)) {
        found.insert(tag.clone(), "text".into());
    }
    for (name, value) in line.fields.iter().filter(|(n, _)| !audit(n)) {
        let kind = match value.as_ref().unwrap().kind {
            "i64" | "u64" => "integer",
            "f64" => "number",
            "bool" => "flag",
            _ => "text",
        };
        found.insert(name.clone(), kind.into());
    }
    if line.timestamp.is_some() {
        let time = writer
            .profile()
            .profile()
            .fields
            .iter()
            .find(|f| f.role == Some(kyubi_clr::output::Role::Time))
            .unwrap();
        found.insert(time.name.clone(), "integer".into());
    }
    found
}

/// Parquet through its own encoder: each record is the CLR writer's typed row as the files
/// output writes it, one file per table the format names, read back by the Parquet reader; the
/// readings table's columns (the audit set aside) agree with the edge schema.
#[test]
fn a_parquet_file_has_the_columns_and_types_its_edge_schema_describes() {
    use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
    let (schema, _) = signed("native-parquet");
    let log = kyubi_core::testing::sample_log();
    let settings = native_parquet_settings();
    let writer = native_parquet::writer(&settings).unwrap();
    let readings = writer.profile().profile().tables.clone().unwrap().readings;
    // A folder and a bucket destination write these same bytes (one encoder, two places).
    let files = native_parquet::files(&log, &records(), None, Some("agrees@1")).unwrap();
    assert!(
        files.contains_key(&readings),
        "no readings file: {:?}",
        files.keys()
    );
    for (table, bytes) in files {
        let reader = ParquetRecordBatchReaderBuilder::try_new(bytes::Bytes::from(bytes)).unwrap();
        if table != readings {
            continue;
        }
        let mut found = agree::Found::new();
        for field in reader.schema().fields() {
            // The audit set is the record's identity, not a field of the row.
            if field.name().starts_with("kyubi_") {
                continue;
            }
            let native = arrow_word(field.data_type());
            let central = schema.native.get(native).unwrap_or_else(|| {
                panic!("parquet writes `{native}`, a type the edge schema does not know")
            });
            found.insert(field.name().clone(), central.clone());
        }
        assert_agrees("parquet", &schema, &found);
    }
    assert_never("parquet", &schema, &[]);
}

/// The files output's set-up as offered, before anything is chosen.
fn native_parquet_settings() -> kyubi_adapter_contract::connection_setup::SetupDraft {
    native_parquet::manifest("native-parquet".into(), "0".repeat(64), 1)
        .unwrap()
        .setup
        .initial_draft()
        .unwrap()
}

/// The Parquet/Arrow physical type word the edge schema's `[native]` table names.
fn arrow_word(kind: &arrow_schema::DataType) -> &'static str {
    use arrow_schema::DataType as T;
    match kind {
        T::Utf8 | T::LargeUtf8 | T::Utf8View => "text",
        T::UInt64 => "uint64",
        T::UInt8 => "uint8",
        T::Int64 => "int64",
        T::Float64 => "double",
        T::Boolean => "boolean",
        T::Timestamp(..) => "timestamp",
        T::Binary | T::LargeBinary | T::FixedSizeBinary(_) | T::BinaryView => "binary",
        _ => "unknown",
    }
}

/// MQTT JSON through its own projection: each body is the CLR writer's (hole 60), read back as
/// JSON against the edge schema; describe and the writer cannot drift.
#[tokio::test]
async fn mqtt_json_publishes_the_payload_its_edge_schema_describes() {
    use kyubi_mqtt::{KokonoeProjection, PointPath, Projection, TopicMap, TopicRoot, TopicTree};
    let (schema, lines) = signed("native-mqtt");
    let log = kyubi_core::testing::sample_log();
    let envelopes = records();
    let points: std::collections::BTreeMap<_, _> = envelopes
        .iter()
        .filter_map(|e| match e.record() {
            kyubi_core::Record::RawPayload(r) => Some((
                r.channel.id(),
                PointPath::unmapped(&r.channel.device, &r.channel.address).unwrap(),
            )),
            _ => None,
        })
        .collect();
    let tree = TopicTree::new(
        TopicRoot::new("kokonoe").unwrap(),
        TopicRoot::new("kokonoe-meta").unwrap(),
    );
    let map = TopicMap::build(tree, points).unwrap();
    let writer = kyubi_mqtt::package::json_writer(None).unwrap();
    let mut projection = KokonoeProjection::new(log, map, writer.clone());
    projection.contract(Some("agrees@1"));
    let mut held = std::collections::BTreeSet::new();
    let mut published = 0;
    for envelope in &envelopes {
        if let Projection::Publish(p) = projection.project(envelope) {
            let body: serde_json::Value = serde_json::from_slice(p.message.bytes()).unwrap();
            held.extend(json(&body).into_keys());
            assert_body("mqtt", &schema, &body, envelope);
            published += 1;
        }
    }
    assert!(published > 0, "no reading was published");
    // The package's own describe, asked as the host asks before a batch.
    use kyubi_sink_process::server::Backend;
    let mut package = kyubi_mqtt::package::Package::<kyubi_mqtt::MqttKokonoeTransport>::new(
        kyubi_mqtt::package::Format::Json,
        kyubi_mqtt::package::policy().unwrap(),
        std::path::PathBuf::new(),
        None,
    );
    package.lines(lines.clone());
    let answered = package.describe(containers(&lines)).await.unwrap();
    assert_tied("mqtt", &schema, &lines, &emitted(&writer), &held, &answered);
    // Every field the schema maps from a central part is written by some record.
    assert_never("mqtt", &schema, &[]);
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;

#[test]
fn sparkplug_sends_typed_metrics_and_the_quality_a_scada_reads() {
    use kyubi_mqtt::{BdSeq, PointPath, SparkplugFace, SparkplugId, SparkplugMap, SparkplugPoint};
    let (schema, _) = signed("native-mqtt-sparkplug");
    let log = kyubi_core::testing::sample_log();
    let envelopes = readings();
    let mut points: Vec<SparkplugPoint> = Vec::new();
    for (n, e) in envelopes.iter().enumerate() {
        if let kyubi_core::Record::RawPayload(r) = e.record()
            && !points.iter().any(|p| p.channel == r.channel.id())
        {
            let s = |v: &str| v.to_owned();
            points.push(SparkplugPoint {
                channel: r.channel.id(),
                point: PointPath::mapped(schema_fixture::resolved([
                    s("ent"),
                    s("site"),
                    s("area"),
                    s("unit"),
                    format!("tk-{n}"),
                    s("level"),
                ])),
                encoding: r.channel.encoding,
                unit: Some(kyubi_core::UnitOfMeasure::new("m").unwrap()),
            });
        }
    }
    let map = SparkplugMap::build(
        SparkplugId::new("site").unwrap(),
        SparkplugId::new("edge01").unwrap(),
        points,
    )
    .unwrap();
    let layout = kyubi_mqtt::layout::Layout::default();
    let mut face = SparkplugFace::new(log, map, None).with_layout(layout.clone());
    // The birth first (it names every metric), then each reading's data message with it.
    let _birth = face.birth(BdSeq::new(1), kyubi_core::TimestampMs::new(1_000));
    let messages: Vec<_> = envelopes
        .iter()
        .filter_map(|e| face.data(e).map(|m| (m.topic, m.payload, e)))
        .collect();
    let mut data = 0;
    for (topic, payload, envelope) in messages {
        let levels: Vec<&str> = topic.split('/').collect();
        let [_, _group, kind, _node, rest @ ..] = levels.as_slice() else {
            continue;
        };
        if !kind.contains("DATA") {
            continue;
        }
        let proto = kyubi_mqtt::sparkplug_proto::to_proto(&payload);
        for metric in &proto.metrics {
            if metric.value.is_none() {
                continue;
            }
            let mut found = agree::Found::new();
            found.insert("group".into(), "text".into());
            found.insert("edge_node".into(), "text".into());
            if !rest.is_empty() {
                found.insert("device".into(), "text".into());
            }
            found.insert(
                "metric.value".into(),
                datatype(metric.datatype.unwrap()).into(),
            );
            if metric.timestamp.is_some() {
                found.insert("metric.timestamp".into(), "integer".into());
            }
            let props = metric.properties.clone().unwrap_or_default();
            for (key, value) in props.keys.iter().zip(&props.values) {
                let central = datatype(value.r#type.unwrap());
                if *key == layout.sparkplug_quality.property {
                    found.insert("metric.quality".into(), central.into());
                    assert_eq!(value.r#type, Some(3), "quality is an Int32 a SCADA reads");
                } else if Some(key) == layout.keys.get("unit") {
                    found.insert("metric.unit".into(), central.into());
                }
            }
            assert!(
                found.contains_key("metric.quality"),
                "{topic}: no quality property"
            );
            assert_record(
                "sparkplug",
                &schema,
                &found,
                &agree::Found::from([("metric.value".into(), value_type(envelope).into())]),
            );
            data += 1;
        }
    }
    assert!(data > 0, "no data metric was sent");
    // A template's name is sent only in the template shape (`[sparkplug] shape = "templates"`),
    // not the flat one this case runs.
    assert_never("sparkplug", &schema, &["template.name"]);
}

/// A Sparkplug B datatype code as the central type it reads as.
fn datatype(code: u32) -> &'static str {
    match code {
        1..=8 => "integer",
        9 | 10 => "number",
        11 => "flag",
        13 => "time",
        12 | 14 | 15 => "text",
        _ => "unknown",
    }
}
