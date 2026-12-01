#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::testing::sample_log;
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
            holds: false,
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
        deliver_window(&records, &policy, policy.in_flight, |record| {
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
    let error = deliver_window(&[()], &policy, policy.in_flight, |_| {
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
        let mut delivery = Box::pin(backend.deliver(readings(6)));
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

/// `n` readings of one point, sealed in one chain of the sample log.
fn readings(n: i64) -> Vec<Envelope> {
    let mut chain = kyubi_core::Chain::new(sample_log());
    (1..=n)
        .map(|i| {
            chain
                .append(kyubi_context_contract::testing::reading(1000 + i, i, true))
                .unwrap()
        })
        .collect()
}

/// The setup a test opens with: every default, and the mock cluster's brokers and topic.
fn settings(cluster: &MockCluster<'_, rdkafka::producer::DefaultProducerContext>) -> SetupDraft {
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
    settings
}

/// An opened backend on a cluster with the readings topic and the context stream.
async fn opened(cluster: &MockCluster<'_, rdkafka::producer::DefaultProducerContext>) -> Producer {
    let stream = kyubi_sink_context::publication::Layout::load("layout.toml")
        .unwrap()
        .stream;
    cluster.create_topic("evidence", 1, 1).unwrap();
    cluster.create_topic(&stream, 1, 1).unwrap();
    let mut backend = Producer::new(policy().unwrap());
    backend
        .open(
            sample_log(),
            settings(cluster),
            vec![],
            CredentialValues::new(),
        )
        .await
        .unwrap();
    backend
}

/// Will send: the records the delivery writes, newest first, nothing produced: each reading and
/// context set as the JSON its write profile writes, with the audit set as its headers.
#[tokio::test]
async fn a_preview_shows_the_written_records_and_produces_nothing() {
    let stream = kyubi_sink_context::publication::Layout::load("layout.toml")
        .unwrap()
        .stream;
    let cluster = MockCluster::new(1).unwrap();
    let mut backend = opened(&cluster).await;
    let evidence = kyubi_context_contract::testing::evidence();
    let (records, _) = backend.records(&evidence).unwrap();
    let limit = std::num::NonZeroUsize::new(2).unwrap();
    let (items, more) = backend
        .preview(evidence.clone(), vec![], limit)
        .await
        .unwrap();
    assert_eq!(items.len(), 2.min(records.len()));
    assert_eq!(items.len() as u64 + more, records.len() as u64);
    let (all, _) = backend
        .preview(
            evidence.clone(),
            vec![],
            std::num::NonZeroUsize::new(64).unwrap(),
        )
        .await
        .unwrap();
    for (item, (at, m)) in all.iter().zip(records.iter().rev()) {
        assert_eq!(item.place, format!("topic {}", m.topic()[0]));
        let text: String = item.pieces.iter().map(|p| p.text.as_str()).collect();
        assert!(text.contains('{'), "{text}");
        assert!(
            text.contains(&format!("kyubi-position: {}", at.get())),
            "{text}"
        );
        assert!(text.contains("kyubi-format: readable-json@2"), "{text}");
    }
    assert!(all.iter().any(|i| i.place == format!("topic {stream}")));
    // A preview reads on a copy: the writer reads the same records the same way afterwards.
    assert_eq!(
        backend.records(&evidence).unwrap().0.len(),
        records.len(),
        "the preview left the writer as it was"
    );
    assert_eq!(backend.producer.as_ref().unwrap().in_flight_count(), 0);
    backend.close().await.unwrap();
}

/// Every record goes through the one writer: a reading and a gap to the readings topic keyed by
/// their point, a context set to the context stream; a kind the format does not send is declared
/// so with why (shown on "Will send"), never dropped unsaid. Every message carries the contract it is written under (hole 50), in its
/// body and headers. A message over the cap is refused plainly, naming its record.
#[tokio::test]
async fn readings_and_context_sets_are_written_and_an_oversize_message_is_refused() {
    use kyubi_core::{DataGap, GapCause, Record, TimestampMs};
    let stream = kyubi_sink_context::publication::Layout::load("layout.toml")
        .unwrap()
        .stream;
    let cluster = MockCluster::new(1).unwrap();
    let mut backend = opened(&cluster).await;
    backend.contract(Some("lake@7".into()));
    let mut chain = kyubi_core::Chain::new(sample_log());
    let mut records: Vec<Record> = kyubi_context_contract::testing::evidence()
        .iter()
        .map(|e| e.record().clone())
        .collect();
    let written = records.len() + 1;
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
    let (messages, not_sent) = backend.records(&envelopes).unwrap();
    assert_eq!(
        messages.len(),
        written,
        "readings, context sets and the gap"
    );
    let checks: Vec<_> = envelopes[written..]
        .iter()
        .map(|e| ("CheckResult", e.id()))
        .collect();
    assert_eq!(
        not_sent
            .iter()
            .map(|n| (n.kind.as_str(), n.at))
            .collect::<Vec<_>>(),
        checks,
        "the check results are declared not sent, by position"
    );
    let (items, _) = backend
        .preview(
            envelopes.clone(),
            vec![],
            std::num::NonZeroUsize::new(64).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        items.iter().filter(|i| i.place == "not sent").count(),
        3,
        "Will send shows what is not sent"
    );
    for (at, m) in &messages {
        let envelope = &envelopes[usize::try_from(at.get() - 1).unwrap()];
        let headers = m.audit().headers();
        assert_eq!(headers[0].1, sample_log().to_string());
        assert_eq!(headers[1].1, sample_log().genesis().to_string());
        assert_eq!(headers[3].1, envelope.hash().to_string());
        assert_eq!(headers[5], ("kyubi-contract", "lake@7".to_owned()));
        let body: serde_json::Value = serde_json::from_slice(m.bytes()).unwrap();
        assert_eq!(
            (&body["contract"], &body["contract_version"]),
            (&"lake".into(), &7.into())
        );
        if let Record::RawPayload(reading) = envelope.record() {
            assert!(body.get("readable").is_some(), "{body}");
            assert_eq!(m.topic(), ["evidence"]);
            assert_eq!(m.key(), Some(reading.channel.id().to_string().as_str()));
        } else if let Record::DataGap(gap) = envelope.record() {
            assert_eq!(
                body["gap"]["cause"],
                GapCause::Disconnected.code(),
                "{body}"
            );
            assert_eq!(m.topic(), ["evidence"]);
            assert_eq!(m.key(), Some(gap.channel.to_string().as_str()));
        } else {
            assert_eq!(m.topic(), std::slice::from_ref(&stream));
        }
    }
    // The cap counts what Kafka counts: key, headers and body and Kafka's own fields. A message
    // exactly at the cap goes; one byte less and it is refused, though its body alone fits.
    let (_, largest) = messages
        .iter()
        .max_by_key(|(_, m)| size(m, backend.overhead))
        .unwrap();
    let largest_size = size(largest, backend.overhead);
    assert!(
        largest_size
            > largest.key().map_or(0, str::len) + largest.bytes().len() + backend.overhead.record,
        "headers are counted"
    );
    backend.max_message_bytes = largest_size;
    assert!(backend.records(&envelopes).is_ok());
    backend.max_message_bytes = largest_size - 1;
    let refused = backend.records(&envelopes).err().unwrap().to_string();
    assert!(refused.contains("more than this output sends"), "{refused}");
    assert!(
        refused.contains(&format!("{largest_size} bytes")),
        "{refused}"
    );
    backend.max_message_bytes = largest.bytes().len();
    assert!(
        backend.records(&envelopes).is_err(),
        "the body alone is not the message"
    );
    // Delivered, the message over the cap is refused with why, naming its record: the host
    // sets it aside and moves on, never a failure tried again for ever; every message before it
    // is sent.
    backend.max_message_bytes = largest_size - 1;
    let largest_at = messages
        .iter()
        .find(|(_, m)| size(m, backend.overhead) == largest_size)
        .unwrap()
        .0;
    match backend.deliver(envelopes.clone()).await {
        Err(Error::Refused { at, reason }) => {
            assert_eq!(at, largest_at);
            assert!(reason.contains("more than this output sends"), "{reason}");
        }
        other => panic!("an oversize message is refused, not {other:?}"),
    }
    // What went out is every message before the refused one, on its own topic, in order; the
    // refused one and nothing after it.
    let within = std::time::Duration::from_secs(10);
    for topic in ["evidence", stream.as_str()] {
        let landed: Vec<Vec<u8>> =
            crate::testing::read(&cluster.bootstrap_servers(), topic, within)
                .into_iter()
                .map(|l| l.body)
                .collect();
        let before: Vec<Vec<u8>> = messages
            .iter()
            .filter(|(at, m)| {
                *at < largest_at && m.topic().first().map(String::as_str) == Some(topic)
            })
            .map(|(_, m)| m.bytes().to_vec())
            .collect();
        assert_eq!(
            landed, before,
            "{topic}: the messages before the oversize one went out"
        );
    }
    backend.close().await.unwrap();
}

/// The format is the connection's one setting: a format the package does not serve, one at a
/// version it does not have, and a topic Kafka cannot hold are refused before anything is sent.
#[tokio::test]
async fn an_unserved_format_and_a_topic_kafka_cannot_hold_are_refused_at_open() {
    let cluster = MockCluster::new(1).unwrap();
    cluster.create_topic("evidence", 1, 1).unwrap();
    // A format the setup does not offer is refused with the setup's own check; a topic only
    // the addressing rule can judge is refused with its reason.
    for (key, value, said) in [
        ("format", "readable-json@9", ""),
        ("format", "kyubi-envelope-v1", ""),
        (
            "topic",
            "evidence/../x",
            "a character this transport's parts cannot hold",
        ),
        (
            "topic",
            "ev idence",
            "a character this transport's parts cannot hold",
        ),
    ] {
        let mut settings = settings(&cluster);
        settings.values.insert(key.into(), value.into());
        let mut backend = Producer::new(policy().unwrap());
        let refused = backend
            .open(sample_log(), settings, vec![], CredentialValues::new())
            .await
            .err()
            .unwrap_or_else(|| panic!("{key} = {value} opened"))
            .to_string();
        assert!(refused.contains(said), "{key} = {value}: {refused}");
    }
}

/// The shape this package serves is the write profile its records are written in, by its own
/// `id@version`, so a new profile version cannot leave it behind.
#[test]
fn the_served_shape_is_the_write_profile_the_records_are_written_in() {
    let served = compatibility().unwrap().formats();
    let writer = kyubi_clr::writer::Writer::selected(
        None,
        include_str!("../../../connectors/native-kafka/formats.toml"),
        &served,
    )
    .unwrap();
    assert_eq!(served, [writer.profile().cite()]);
}

/// "Describe yourself" (hole 49) against librdkafka's own mock cluster: the topic is there
/// with partitions, so each mapped field the write profile writes is answered as this output's
/// own (unchecked); a field it does not write is unanswered; a topic the cluster no longer has
/// is said, naming it, not taken for an empty answer.
#[tokio::test]
async fn describe_checks_the_topic_and_answers_the_fields_its_profile_writes() {
    use kyubi_adapter_contract::adapter_sink::{DescribedSource, MappedLine};
    let cluster = MockCluster::new(1).unwrap();
    let mut backend = opened(&cluster).await;
    let line = |part: &str, field: &str| MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    };
    backend.lines(vec![
        line("signal", "readable.point"),
        line("value", "readable.value"),
        line("unit", "readable.measured_in"),
    ]);
    let got = backend.describe(vec!["readable".into()]).await.unwrap();
    let answered: Vec<&str> = got.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(answered, ["readable.point", "readable.value"], "{got:?}");
    assert!(got.iter().all(|f| f.source == DescribedSource::SelfMade));
    // And the body really holds them there.
    let (_, m) = &backend.records(&readings(1)).unwrap().0[0];
    let body: serde_json::Value = serde_json::from_slice(m.bytes()).unwrap();
    assert!(body["readable"].get("point").is_some(), "{body}");
    assert!(body["readable"].get("measured_in").is_none(), "{body}");
    kyubi_sink_process::conformance::describe_claims_only_what_is_written(
        &manifest(
            "kyubi-kafka".into(),
            "0000000000000000000000000000000000000000000000000000000000000000".into(),
            1,
        )
        .unwrap(),
        &mut backend,
        line("signal", "readable.point"),
        vec!["readable".into()],
    )
    .await;
    // Not asked about the container: nothing to answer.
    assert!(backend.describe(Vec::new()).await.unwrap().is_empty());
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

/// Every value kind and its edge cases (holes 55 and 58) through this package's own writer:
/// integers past 2^53 as text, NaN and infinity as no value with a recorded loss, bytes as
/// base64, JSON embedded exactly; each message well within Kafka's limit.
#[tokio::test]
async fn every_value_kind_goes_out_as_its_write_profile_says() {
    let cluster = MockCluster::new(1).unwrap();
    let backend = opened(&cluster).await;
    let values: Vec<_> = kyubi_clr::writer::matrix::json_values()
        .into_iter()
        .map(|(v, _)| v)
        .collect();
    let messages = backend
        .records(&kyubi_clr::writer::matrix::readings(&sample_log(), &values))
        .unwrap()
        .0;
    kyubi_clr::writer::matrix::assert_json_messages(&messages);
}

/// Hostile text (a topic or key aimed at Kafka's syntax, a header break, NUL, quotes, a JSON
/// breaker) in a reading goes out as data: the key is the channel's identity, the topic the
/// configured one, the headers the audit set exactly (no text from the reading), the body valid
/// JSON holding the text exactly.
#[tokio::test]
async fn hostile_text_in_a_reading_is_data_never_addressing() {
    let cluster = MockCluster::new(1).unwrap();
    let backend = opened(&cluster).await;
    let hostile = "evidence/../x\"},{\"injected\":1}\r\nX-Injected: 1 \u{0} \\ ; DROP TABLE";
    let messages = backend
        .records(&kyubi_clr::writer::matrix::readings(
            &sample_log(),
            &[kyubi_clr::seal::Typed::Utf8(hostile.into())],
        ))
        .unwrap()
        .0;
    let (_, m) = &messages[0];
    assert_eq!(m.topic(), ["evidence"]);
    let body: serde_json::Value = serde_json::from_slice(m.bytes()).unwrap();
    assert_eq!(body["readable"]["value"], hostile);
    assert!(body.get("injected").is_none(), "{body}");
    let headers = m.audit().headers();
    assert_eq!(
        headers.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        [
            "kyubi-log",
            "kyubi-log-genesis",
            "kyubi-position",
            "kyubi-hash",
            "kyubi-format",
            "kyubi-contract"
        ]
    );
    for (name, value) in &headers {
        assert!(
            !value.contains("injected") && !value.contains("DROP TABLE") && !value.contains('\n'),
            "{name}: {value}"
        );
    }
}

/// Load: the writer's cost per record does not grow with the batch, and a full batch of the
/// host's size encodes well inside its confirmation deadline (rule 14).
#[tokio::test]
async fn a_large_batch_encodes_in_time_proportional_to_its_records() {
    let cluster = MockCluster::new(1).unwrap();
    let backend = opened(&cluster).await;
    let values = |n: usize| vec![kyubi_clr::seal::Typed::F64(1.5); n];
    let time = |n: usize| {
        let readings = kyubi_clr::writer::matrix::readings(&sample_log(), &values(n));
        let started = std::time::Instant::now();
        let (messages, _) = backend.records(&readings).unwrap();
        assert_eq!(messages.len(), n);
        started.elapsed()
    };
    let small = time(1_000);
    let large = time(10_000);
    // Ten times the records, at most twenty times the time (no per-batch quadratic work).
    assert!(
        large < small * 20 + Duration::from_millis(50),
        "{small:?} then {large:?}"
    );
    assert!(
        large < Duration::from_millis(backend.policy.ack_timeout_ms.get()),
        "{large:?}"
    );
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

/// The plant's saved Kafka connection (its format as `payload_shape = "kafka-json@2"`, and the
/// `layout` choice) carries into settings this version opens with, by the package's own data;
/// as saved it does not.
#[test]
fn a_saved_payload_shape_carries_into_the_format_setting() {
    let declaration = declaration().unwrap();
    let mut saved = declaration.initial_draft().unwrap();
    for (name, value) in [("brokers", "127.0.0.1:9092"), ("topic", "evidence")] {
        saved.values.insert(name.into(), value.into());
    }
    let format = saved
        .values
        .remove(kyubi_adapter_contract::adapter_versions::FORMAT)
        .unwrap();
    assert_eq!(format, "readable-json@2");
    saved
        .values
        .insert("payload_shape".into(), "kafka-json@2".into());
    saved.values.insert("layout".into(), "context".into());
    assert!(declaration.validate_draft_details(&saved).is_err());
    let (carried, said) = compatibility()
        .unwrap()
        .carry(&declaration, &saved)
        .unwrap()
        .unwrap();
    declaration.validate_draft_details(&carried).unwrap();
    assert_eq!(
        carried.values[kyubi_adapter_contract::adapter_versions::FORMAT],
        "readable-json@2"
    );
    assert!(said.iter().any(|s| s.contains("payload_shape")), "{said:?}");
    assert!(said.iter().any(|s| s.contains("layout")), "{said:?}");
}
