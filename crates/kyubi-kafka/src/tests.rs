#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::testing::{sample_log, sealed_chain};
use rdkafka::mocking::MockCluster;
use std::{collections::BTreeMap, time::Duration};

#[tokio::test]
async fn twenty_thousand_neutral_mappings_fit_the_real_open_frame() {
    use kyubi_adapter_contract::adapter_sink::{Operation, Request, VERSION};
    use kyubi_context_contract::context::{Path, ResolvedContext};
    let cluster = MockCluster::new(1).unwrap();
    cluster.create_topic("evidence", 1, 1).unwrap();
    let declaration = declaration().unwrap();
    let mut settings = SetupDraft {
        adapter: declaration.id,
        values: declaration
            .fields
            .iter()
            .map(|field| (field.id.clone(), field.default.clone().unwrap_or_default()))
            .collect(),
    };
    settings.values.extend([
        ("brokers".into(), cluster.bootstrap_servers()),
        ("topic".into(), "evidence".into()),
        ("security_protocol".into(), "plaintext".into()),
    ]);
    let mappings: Vec<_> = (0..20_000)
        .map(|point| {
            let address = format!("opaque://equipment/line/point-{point:032}");
            let context = ResolvedContext {
                path: Path::Raw(address.clone()),
                topic: address.clone(),
                owner: Some("collector".into()),
                name: Some(address.clone()),
                role: None,
                edition: None,
            };
            MappingRow {
                channel: format!("{point:064x}"),
                fields: BTreeMap::from([
                    ("device".into(), "collector".into()),
                    ("address".into(), address),
                    ("encoding".into(), "u64be".into()),
                    ("context".into(), serde_json::to_string(&context).unwrap()),
                ]),
            }
        })
        .collect();
    let mut open = serde_json::to_value(Request {
        version: VERSION,
        request_id: 1,
        operation: Operation::Open {
            log: sample_log().to_string(),
            settings,
            mappings,
        },
    })
    .unwrap();
    open["operation"]["credentials"] = serde_json::json!({});
    let mut input = serde_json::to_vec(&open).unwrap();
    input.push(b'\n');
    println!("20,000-point Open: {} bytes", input.len());
    let close = Request {
        version: VERSION,
        request_id: 2,
        operation: Operation::Close {},
    };
    serde_json::to_writer(&mut input, &close).unwrap();
    input.push(b'\n');
    let policy = policy().unwrap();
    let mut backend = Producer::new(policy.clone());
    kyubi_sink_process::server::serve(input.as_slice(), tokio::io::sink(), &mut backend, policy)
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn queue_full_after_confirmation_keeps_order_and_window() {
    use std::{cell::RefCell, rc::Rc};
    for window in [1_usize, 3] {
        let mut policy = policy().unwrap();
        policy.in_flight = window.try_into().unwrap();
        // The fake holds each slot for N admission attempts after confirmation.
        let state = Rc::new(RefCell::new((0_usize, 0_usize, Vec::new(), Vec::new())));
        let records: Vec<_> = (0..window * 3).collect();
        deliver_window(records.clone(), &policy, policy.in_flight, |record| {
            let mut current = state.borrow_mut();
            if current.1 > 0 {
                current.1 -= 1;
                return Err((Error::Detail("local queue full".into()), true));
            }
            current.0 += 1;
            assert!(current.0 <= window);
            current.2.push(*record);
            let state = state.clone();
            let record = *record;
            Ok(async move {
                let mut current = state.borrow_mut();
                current.0 -= 1;
                current.1 = window;
                current.3.push(record);
                Ok(())
            })
        })
        .await
        .unwrap();
        let current = state.borrow();
        assert_eq!(current.0, 0);
        assert_eq!(current.2, records);
        assert_eq!(current.3, records);
    }
}

#[tokio::test(start_paused = true)]
async fn queue_full_deadline_preserves_cause_without_confirmation() {
    let policy = policy().unwrap();
    let started = tokio::time::Instant::now();
    let error = deliver_window(vec![()], &policy, policy.in_flight, |_| {
        Err::<std::future::Ready<Result<(), Error>>, _>((
            Error::Detail("local queue full".into()),
            true,
        ))
    })
    .await
    .unwrap_err();
    assert!(matches!(error, Error::Detail(ref cause) if cause == "local queue full"));
    assert_eq!(
        started.elapsed(),
        Duration::from_millis(policy.ack_timeout_ms.get().div_ceil(2))
    );
}

#[tokio::test]
async fn broker_outage_keeps_the_declared_window_outstanding_until_confirmation() {
    // No confirmations can race the queue observation: the broker is down.
    // Exercise both the serial budget and a non-default concurrent budget.
    for window in [1_usize, 3] {
        let cluster = MockCluster::new(1).unwrap();
        cluster.create_topic("evidence", 1, 1).unwrap();
        let declaration = declaration().unwrap();
        let mut settings = SetupDraft {
            adapter: declaration.id,
            values: declaration
                .fields
                .iter()
                .map(|field| (field.id.clone(), field.default.clone().unwrap_or_default()))
                .collect(),
        };
        settings.values.extend([
            ("brokers".into(), cluster.bootstrap_servers()),
            ("topic".into(), "evidence".into()),
            ("security_protocol".into(), "plaintext".into()),
        ]);
        let mut policy = policy().unwrap();
        policy.in_flight = window.try_into().unwrap();
        policy.ack_timeout_ms = 5000.try_into().unwrap();
        let mut backend = Producer::new(policy);
        let log = sample_log();
        backend
            .open(log.clone(), settings, vec![], CredentialValues::new())
            .await
            .unwrap();
        let observer = backend.producer.as_ref().unwrap().clone();
        cluster.broker_down(1).unwrap();
        let mut delivery = Box::pin(backend.deliver(sealed_chain(&log, 6)));
        assert!(
            futures_util::poll!(&mut delivery).is_pending(),
            "a down broker cannot confirm a batch"
        );
        assert_eq!(
            usize::try_from(observer.in_flight_count()).unwrap(),
            window,
            "admit the entire window, and no more, before waiting for a broker round-trip"
        );
        cluster.broker_up(1).unwrap();
        let through = tokio::time::timeout(Duration::from_secs(10), delivery)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(through.get(), 6);
        backend.close().await.unwrap();
    }
}

/// A real broker with topic auto-creation off has only the topics an operator made. When the
/// context stream is not one of them, a batch holding a context snapshot can never be confirmed:
/// say so at once, naming the topic, and send nothing, rather than publish the batch's readings
/// again on every retry while the acknowledged position stays where it was.
#[tokio::test]
async fn a_missing_context_topic_fails_the_batch_at_once_and_sends_nothing() {
    let stream = kyubi_sink_context::publication::Layout::load("layout.toml")
        .unwrap()
        .stream;
    let cluster = MockCluster::new(1).unwrap();
    cluster.create_topic("evidence", 1, 1).unwrap();
    cluster
        .topic_error(
            &stream,
            rdkafka::types::RDKafkaRespErr::RD_KAFKA_RESP_ERR_UNKNOWN_TOPIC_OR_PART,
        )
        .unwrap();
    let declaration = declaration().unwrap();
    let mut settings = SetupDraft {
        adapter: declaration.id,
        values: declaration
            .fields
            .iter()
            .map(|field| (field.id.clone(), field.default.clone().unwrap_or_default()))
            .collect(),
    };
    settings.values.extend([
        ("brokers".into(), cluster.bootstrap_servers()),
        ("topic".into(), "evidence".into()),
        ("security_protocol".into(), "plaintext".into()),
    ]);
    let mut policy = policy().unwrap();
    policy.ack_timeout_ms = 20_000.try_into().unwrap();
    let mut backend = Producer::new(policy);
    let evidence = kyubi_context_contract::testing::evidence();
    backend
        .open(sample_log(), settings, vec![], CredentialValues::new())
        .await
        .unwrap();
    let observer = backend.producer.as_ref().unwrap().clone();
    let error = tokio::time::timeout(Duration::from_secs(5), backend.deliver(evidence))
        .await
        .expect("a batch that can never be confirmed must fail before the message timeout")
        .unwrap_err();
    assert!(error.to_string().contains(&stream), "{error}");
    assert_eq!(
        observer.in_flight_count(),
        0,
        "nothing of the batch was sent"
    );
    backend.close().await.unwrap();
}

/// Will send: the records the delivery encodes, newest first, nothing produced; a sealed record
/// is shown by its size and first bytes, a context message as its JSON.
#[tokio::test]
async fn a_preview_shows_the_encoded_records_and_produces_nothing() {
    let stream = kyubi_sink_context::publication::Layout::load("layout.toml")
        .unwrap()
        .stream;
    let cluster = MockCluster::new(1).unwrap();
    cluster.create_topic("evidence", 1, 1).unwrap();
    cluster.create_topic(&stream, 1, 1).unwrap();
    let declaration = declaration().unwrap();
    let mut settings = SetupDraft {
        adapter: declaration.id,
        values: declaration
            .fields
            .iter()
            .map(|field| (field.id.clone(), field.default.clone().unwrap_or_default()))
            .collect(),
    };
    settings.values.extend([
        ("brokers".into(), cluster.bootstrap_servers()),
        ("topic".into(), "evidence".into()),
        ("security_protocol".into(), "plaintext".into()),
    ]);
    let mut backend = Producer::new(policy().unwrap());
    backend
        .open(sample_log(), settings, vec![], CredentialValues::new())
        .await
        .unwrap();
    let evidence = kyubi_context_contract::testing::evidence();
    let records = delivered(&backend, &evidence).unwrap();
    let limit = std::num::NonZeroUsize::new(2).unwrap();
    let (items, more) = backend
        .preview(evidence.clone(), vec![], limit)
        .await
        .unwrap();
    assert_eq!(items.len(), 2.min(records.len()));
    assert_eq!(items.len() as u64 + more, records.len() as u64);
    let (all, _) = backend
        .preview(evidence, vec![], std::num::NonZeroUsize::new(64).unwrap())
        .await
        .unwrap();
    for (item, m) in all.iter().zip(records.iter().rev()) {
        assert_eq!(item.place, format!("topic {}", m.topic));
        let text: String = item.pieces.iter().map(|p| p.text.as_str()).collect();
        // Every message is JSON now: a reading's body as its edge schema describes it, a
        // context message as before; the sealed record travels in the headers.
        assert!(text.contains('{'), "{text}");
        assert!(
            text.contains(&format!("kyubi-position: {}", m.position)),
            "{text}"
        );
    }
    assert!(all.iter().any(|i| i.place == format!("topic {stream}")));
    assert_eq!(backend.producer.as_ref().unwrap().in_flight_count(), 0);
    backend.close().await.unwrap();
}

/// Every record kind the log holds encodes through the one encoder: context snapshots as context
/// messages, readings, gaps and any other record as JSON bodies with the sealed record in
/// headers; a message over the cap is refused plainly, naming its record.
#[tokio::test]
async fn every_record_kind_encodes_and_an_oversize_message_is_refused() {
    use kyubi_core::{DataGap, GapCause, Record, TimestampMs};
    let stream = kyubi_sink_context::publication::Layout::load("layout.toml")
        .unwrap()
        .stream;
    let cluster = MockCluster::new(1).unwrap();
    cluster.create_topic("evidence", 1, 1).unwrap();
    cluster.create_topic(&stream, 1, 1).unwrap();
    let declaration = declaration().unwrap();
    let mut settings = SetupDraft {
        adapter: declaration.id,
        values: declaration
            .fields
            .iter()
            .map(|field| (field.id.clone(), field.default.clone().unwrap_or_default()))
            .collect(),
    };
    settings.values.extend([
        ("brokers".into(), cluster.bootstrap_servers()),
        ("topic".into(), "evidence".into()),
        ("security_protocol".into(), "plaintext".into()),
    ]);
    let mut backend = Producer::new(policy().unwrap());
    backend
        .open(sample_log(), settings, vec![], CredentialValues::new())
        .await
        .unwrap();
    // Context snapshots and readings, a gap, and records of other kinds, in one chain.
    let mut chain = kyubi_core::Chain::new(sample_log());
    let mut records: Vec<Record> = kyubi_context_contract::testing::evidence()
        .iter()
        .map(|e| e.record().clone())
        .collect();
    records.push(Record::DataGap(DataGap {
        channel: kyubi_context_contract::testing::channel().id(),
        cause: GapCause::Disconnected,
        last_seen: TimestampMs::new(1_000),
        detected_at: TimestampMs::new(2_000),
        lost: None,
    }));
    records.extend(kyubi_core::testing::sample_records(1..4));
    let envelopes: Vec<_> = records
        .into_iter()
        .map(|r| chain.append(r).unwrap())
        .collect();
    let messages = delivered(&backend, &envelopes).unwrap();
    for envelope in &envelopes {
        let m = messages
            .iter()
            .find(|m| m.position == envelope.id().get())
            .unwrap_or_else(|| panic!("record {} sent nothing", envelope.id().get()));
        assert_eq!(m.hash, envelope.hash().to_string());
        let body: serde_json::Value = serde_json::from_slice(&m.body).unwrap();
        assert!(body.is_object(), "{body}");
        assert!(!m.format.is_empty());
    }
    // The cap counts what Kafka counts: key, headers and body and Kafka's own fields. A message
    // exactly at the cap goes; one byte less and it is refused, though its body alone fits.
    let log = sample_log().to_string();
    let largest = messages
        .iter()
        .max_by_key(|m| m.size(&log, backend.overhead))
        .unwrap();
    let size = largest.size(&log, backend.overhead);
    assert!(
        size > largest.key.len() + largest.body.len() + backend.overhead.record,
        "headers are counted"
    );
    backend.max_message_bytes = size;
    assert!(delivered(&backend, &envelopes).is_ok());
    backend.max_message_bytes = size - 1;
    let refused = delivered(&backend, &envelopes).unwrap_err().to_string();
    assert!(refused.contains("more than this output sends"), "{refused}");
    assert!(refused.contains(&format!("{size} bytes")), "{refused}");
    backend.max_message_bytes = largest.body.len();
    assert!(
        delivered(&backend, &envelopes).is_err(),
        "the body alone is not the message"
    );
    backend.close().await.unwrap();
}

/// What a delivery would send now: the readings layout as the current lines shaped it.
fn delivered(backend: &Producer, envelopes: &[Envelope]) -> Result<Vec<Message>, Error> {
    let readings = backend.readings.as_ref().unwrap().as_ref().unwrap();
    backend.records(envelopes, readings, &backend.format_of(&backend.lines))
}

/// The host sends the signed lines with every batch: the body is reshaped once when they change
/// (the same lines again change nothing), its format is the edge schema's only when written from
/// lines, and lines that cannot shape a body refuse the delivery with the reason.
#[tokio::test]
async fn signed_lines_shape_the_body_once_and_unusable_lines_refuse_with_the_reason() {
    use kyubi_adapter_contract::adapter_sink::MappedLine;
    let stream = kyubi_sink_context::publication::Layout::load("layout.toml")
        .unwrap()
        .stream;
    let cluster = MockCluster::new(1).unwrap();
    cluster.create_topic("evidence", 1, 1).unwrap();
    cluster.create_topic(&stream, 1, 1).unwrap();
    let declaration = declaration().unwrap();
    let mut settings = SetupDraft {
        adapter: declaration.id,
        values: declaration
            .fields
            .iter()
            .map(|field| (field.id.clone(), field.default.clone().unwrap_or_default()))
            .collect(),
    };
    settings.values.extend([
        ("brokers".into(), cluster.bootstrap_servers()),
        ("topic".into(), "evidence".into()),
        ("security_protocol".into(), "plaintext".into()),
    ]);
    let mut backend = Producer::new(policy().unwrap());
    backend
        .open(sample_log(), settings, vec![], CredentialValues::new())
        .await
        .unwrap();
    let envelopes = sealed_chain(&sample_log(), 1);
    let unshaped = delivered(&backend, &envelopes).unwrap();
    assert!(
        unshaped[0].format.starts_with("layout:"),
        "{:?}",
        unshaped[0].format
    );
    let line = |part: &str, field: &str| MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    };
    let lines = vec![line("signal", "readable.tag")];
    backend.lines(lines.clone());
    let m = &delivered(&backend, &envelopes).unwrap()[0];
    let body: serde_json::Value = serde_json::from_slice(&m.body).unwrap();
    assert!(body["readable"].get("tag").is_some(), "{body}");
    assert_eq!(m.format, readings_format().unwrap());
    // The same lines again are not reshaped: with the layout taken away, a reshape would leave
    // nothing to write from.
    let layout = backend.reading_layout.take();
    backend.lines(lines);
    assert!(
        matches!(backend.readings, Some(Ok(_))),
        "the same lines again were reshaped"
    );
    backend.reading_layout = layout;
    backend.lines(vec![line("signal", "readable.not a column")]);
    let refused = backend.deliver(envelopes).await.unwrap_err().to_string();
    assert!(refused.contains("cannot shape"), "{refused}");
    assert_eq!(backend.producer.as_ref().unwrap().in_flight_count(), 0);
    backend.close().await.unwrap();
}

/// The shape this package says it serves is the body it writes from signed lines: its edge
/// schema's `id@version`, read from the schema, so a new version cannot leave it behind.
#[test]
fn the_served_shape_is_the_edge_schema_the_body_is_written_in() {
    let served: Vec<String> = compatibility()
        .unwrap()
        .serves
        .into_iter()
        .map(|s| s.shape)
        .collect();
    assert_eq!(served, [readings_format().unwrap()]);
}

/// "Describe yourself" (hole 49) against librdkafka's own mock cluster: the topic is there
/// with partitions, so each mapped field the body written from the contract's lines carries is
/// answered as this output's own (unchecked), a renamed one under its new name; a part the body
/// does not carry is unanswered; lines that cannot shape a body are refused with the reason; a
/// topic the cluster no longer has is said, naming it, not taken for an empty answer.
#[tokio::test]
async fn describe_checks_the_topic_and_answers_the_fields_its_lines_shape() {
    use kyubi_adapter_contract::adapter_sink::{DescribedSource, MappedLine};
    let cluster = MockCluster::new(1).unwrap();
    cluster.create_topic("evidence", 1, 1).unwrap();
    let declaration = declaration().unwrap();
    let mut settings = SetupDraft {
        adapter: declaration.id,
        values: declaration
            .fields
            .iter()
            .map(|field| (field.id.clone(), field.default.clone().unwrap_or_default()))
            .collect(),
    };
    settings.values.extend([
        ("brokers".into(), cluster.bootstrap_servers()),
        ("topic".into(), "evidence".into()),
        ("security_protocol".into(), "plaintext".into()),
    ]);
    let mut policy = policy().unwrap();
    policy.ack_timeout_ms = 20_000.try_into().unwrap();
    let mut backend = Producer::new(policy);
    backend
        .open(sample_log(), settings, vec![], CredentialValues::new())
        .await
        .unwrap();
    let line = |part: &str, field: &str| MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    };
    // A renamed point is written, so answered under its new name; the readings layout has no
    // unit column, so a unit line is written nowhere and left unanswered.
    backend.lines(vec![
        line("signal", "readable.tag"),
        line("value", "readable.value"),
        line("unit", "readable.measured_in"),
    ]);
    let got = backend.describe(vec!["readable".into()]).await.unwrap();
    let answered: Vec<&str> = got.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(answered, ["readable.tag", "readable.value"], "{got:?}");
    assert!(got.iter().all(|f| f.source == DescribedSource::SelfMade));
    // And the body really holds them there.
    let envelopes = sealed_chain(&sample_log(), 1);
    let body: serde_json::Value =
        serde_json::from_slice(&delivered(&backend, &envelopes).unwrap()[0].body).unwrap();
    assert!(body["readable"].get("tag").is_some(), "{body}");
    kyubi_sink_process::conformance::describe_claims_only_what_is_written(
        &manifest(
            "kyubi-kafka".into(),
            "0000000000000000000000000000000000000000000000000000000000000000".into(),
            1,
        )
        .unwrap(),
        &mut backend,
        line("signal", "readable.tag"),
        vec!["readable".into()],
    )
    .await;
    // The shared check left two lines for the signal: the body holds it under the last one
    // only, so a true answer names that one and not `readable.tag`. A check demanding the first
    // line here would fail this package for answering what its body really holds.
    let got = backend.describe(vec!["readable".into()]).await.unwrap();
    let answered: Vec<&str> = got.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(answered, ["readable.kyubi_never_written"], "{got:?}");
    let body: serde_json::Value =
        serde_json::from_slice(&delivered(&backend, &envelopes).unwrap()[0].body).unwrap();
    assert!(
        body["readable"].get("kyubi_never_written").is_some(),
        "{body}"
    );
    assert!(body["readable"].get("tag").is_none(), "{body}");
    // Not asked about the container: nothing to answer.
    assert!(backend.describe(Vec::new()).await.unwrap().is_empty());
    backend.lines(vec![line("signal", "readable.not a column")]);
    let refused = backend
        .describe(vec!["readable".into()])
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("cannot shape"), "{refused}");
    cluster
        .topic_error(
            "evidence",
            rdkafka::types::RDKafkaRespErr::RD_KAFKA_RESP_ERR_UNKNOWN_TOPIC_OR_PART,
        )
        .unwrap();
    let said = backend.describe(Vec::new()).await.unwrap_err().to_string();
    assert!(said.contains("topic evidence does not exist"), "{said}");
    backend.close().await.unwrap();
}

#[test]
fn a_zero_overhead_in_connection_toml_is_refused_at_load() {
    let shipped = include_str!("../../../connectors/native-kafka/connection.toml");
    let policy = ConnectionPolicy::load(shipped).unwrap();
    assert!(policy.record_overhead_bytes.get() > 0 && policy.header_overhead_bytes.get() > 0);
    for key in ["record_overhead_bytes", "header_overhead_bytes"] {
        let zeroed: String = shipped
            .lines()
            .map(|line| {
                if line.starts_with(&format!("{key} =")) {
                    format!("{key} = 0\n")
                } else {
                    format!("{line}\n")
                }
            })
            .collect();
        assert_ne!(zeroed, shipped, "{key} is in the shipped file");
        assert!(
            ConnectionPolicy::load(&zeroed).is_err(),
            "{key} = 0 must be refused when connection.toml is read"
        );
    }
}
