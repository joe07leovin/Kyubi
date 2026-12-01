//! Soaks (`#[ignore]`): broker flaps mid-stream against a real Mosquitto
//! (ADR 0018, Tests). Never run in the fast gate.
//!
//! Env (both): `KOKONOE_SOAK_HOST` (default 127.0.0.1), `KOKONOE_SOAK_PORT` (1883),
//! `KOKONOE_SOAK_RECORDS` (20000), `KOKONOE_SOAK_SECS` (600, the time limit).
//! Both pass only when the persisted position reaches the last record (every
//! `seq` `PUBACK`ed, contiguous) and no append stalled (worst append under 1 s).
//!
//! # `kokonoe_broker_flap_soak` (SIGKILL, no broker persistence)
//!
//! ```text
//! docker run -d --name kokonoe-mosq -p 1883:1883 eclipse-mosquitto:2 \
//!   mosquitto -c /mosquitto-no-auth.conf
//! # in another shell, flap the broker while the test runs:
//! while true; do sleep 7; docker kill kokonoe-mosq; sleep 3; docker start kokonoe-mosq; done
//! caffeinate -s cargo test -p kyubi-mqtt --test main -- --ignored --nocapture kokonoe_soak::kokonoe_broker_flap_soak
//! ```
//!
//! # `kokonoe_broker_graceful_restart_soak` (docker stop/start, persistence on)
//!
//! `kokonoe-mosq.conf`:
//!
//! ```text
//! listener 1883
//! allow_anonymous true
//! persistence true
//! persistence_location /mosquitto/data/
//! autosave_interval 1
//! autosave_on_changes false
//! max_queued_messages 0
//! ```
//!
//! ```text
//! docker run -d --name kokonoe-mosq-p -p 1883:1883 \
//!   -v "$PWD/kokonoe-mosq.conf:/mosquitto/config/mosquitto.conf:ro" \
//!   -v kokonoe-mosq-data:/mosquitto/data eclipse-mosquitto:2
//! while true; do sleep 7; docker stop -t 5 kokonoe-mosq-p; sleep 3; docker start kokonoe-mosq-p; done
//! caffeinate -s cargo test -p kyubi-mqtt --test main -- --ignored --nocapture kokonoe_soak::kokonoe_broker_graceful_restart_soak
//! ```
//!
//! Mosquitto writes its store on a graceful stop, so the QoS 1 subscriber's
//! persistent session (`clean_session` false) and its queued messages survive
//! the restart. Asserts every `seq` in 1..=N reached the subscriber at least
//! once; duplicates are counted and printed (at-least-once allows them).
#![allow(clippy::unwrap_used)] // Test-only file: fixtures are valid by construction.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kyubi_core::testing::{RecordingAlarms, sample_log, sample_records};
use kyubi_core::{Envelope, LogStore, SeqId, Sink};
use kyubi_mqtt::BrokerAddr;
use kyubi_mqtt::{
    KokonoePublisher, MqttKokonoeTransportBuilder, OutgoingMessage, PositionFile, PublisherConfig,
};
use kyubi_wal::{LogMode, WalConfig, WalWriter};
use rumqttc::{AsyncClient, Event, Incoming, MqttOptions, QoS};

fn env<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn encoder(envelope: &Envelope) -> Option<OutgoingMessage> {
    Some(OutgoingMessage {
        topic: "kokonoe/soak/state".into(),
        payload: format!("{{\"seq\":{}}}", envelope.id().get()).into_bytes(),
        retain: false,
    })
}

/// What the subscriber must prove.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SubscriberCheck {
    /// Count printed only (a killed broker loses its subscriber's queue).
    Informational,
    /// Every seq in 1..=N received at least once; duplicates printed.
    EverySeq,
}

/// Seq -> times received.
type Seen = Arc<Mutex<BTreeMap<u64, u64>>>;

fn missing(seen: &Seen, records: u64) -> Vec<u64> {
    let seen = seen.lock().unwrap();
    (1..=records).filter(|s| !seen.contains_key(s)).collect()
}

async fn run_soak(client_prefix: &str, check: SubscriberCheck) {
    let host: String = env("KOKONOE_SOAK_HOST", "127.0.0.1".to_string());
    let port: u16 = env("KOKONOE_SOAK_PORT", 1883);
    let records: u64 = env("KOKONOE_SOAK_RECORDS", 20_000);
    let limit = Duration::from_secs(env("KOKONOE_SOAK_SECS", 600));

    // QoS 1 subscriber with a persistent session; counts every delivery.
    let seen: Seen = Arc::new(Mutex::new(BTreeMap::new()));
    let mut sub_opts = MqttOptions::new(format!("{client_prefix}-sub"), host.clone(), port);
    sub_opts.set_clean_session(false);
    let (sub, mut sub_loop) = AsyncClient::new(sub_opts, 64);
    sub.subscribe("kokonoe/soak/state", QoS::AtLeastOnce)
        .await
        .unwrap();
    let seen_sub = seen.clone();
    let sub_task = tokio::spawn(async move {
        loop {
            match sub_loop.poll().await {
                Ok(Event::Incoming(Incoming::Publish(p))) => {
                    let text = String::from_utf8_lossy(&p.payload);
                    let seq: u64 = text
                        .trim_start_matches("{\"seq\":")
                        .trim_end_matches('}')
                        .parse()
                        .unwrap();
                    *seen_sub.lock().unwrap().entry(seq).or_insert(0) += 1;
                }
                Ok(Event::Incoming(Incoming::ConnAck(_))) => {
                    let _ = sub.try_subscribe("kokonoe/soak/state", QoS::AtLeastOnce);
                }
                Ok(_) => {}
                Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let cfg = WalConfig::builder(
        dir.path().join("wal"),
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut writer = WalWriter::open(cfg).await.unwrap();

    let mut transport = MqttKokonoeTransportBuilder::new(format!("{client_prefix}-pub"))
        .broker(BrokerAddr::new(host, port, false).unwrap())
        .build()
        .unwrap();
    use kyubi_mqtt::KokonoeTransport;
    transport.connect().await.unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut publisher = KokonoePublisher::open(
        transport,
        encoder as fn(&Envelope) -> Option<OutgoingMessage>,
        file,
        sample_log(),
        PublisherConfig::default(),
    )
    .unwrap();
    let mut reader = writer.reader();
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let pub_task = tokio::spawn(async move {
        let shutdown = Box::pin(async move {
            let _ = stop_rx.await;
        });
        publisher.run(&mut reader, shutdown).await.unwrap();
        publisher
    });

    // Ingest at a steady rate, timing every append: it must never stall.
    let mut worst = Duration::ZERO;
    for n in 1..=records {
        let start = Instant::now();
        writer.append(sample_records(n..n + 1)).await.unwrap();
        worst = worst.max(start.elapsed());
        if n % 1000 == 0 {
            println!("ingested {n}, worst append {worst:?}");
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }

    let last = SeqId::new(records).unwrap();
    let deadline = Instant::now() + limit;
    let position_file = PositionFile::new(dir.path().join("kokonoe.pos"));
    loop {
        let position = position_file.load(&sample_log()).position();
        let seen_n = seen.lock().unwrap().len();
        println!("position {position:?}, subscriber saw {seen_n}/{records}");
        if position == Some(last) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "position did not reach the head in time"
        );
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    stop_tx.send(()).unwrap();
    let publisher = pub_task.await.unwrap();
    assert_eq!(publisher.position(), Some(last));

    if check == SubscriberCheck::EverySeq {
        // Queued deliveries may still be draining after a restart.
        while !missing(&seen, records).is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    } else {
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    sub_task.abort();

    let (seen_n, dups, worst_dup) = {
        let seen = seen.lock().unwrap();
        let dups: u64 = seen.values().map(|c| c - 1).sum();
        let worst_dup = seen.values().copied().max().unwrap_or(0);
        (seen.len(), dups, worst_dup)
    };
    println!(
        "worst append {worst:?}; subscriber saw {seen_n}/{records} distinct seqs, \
         {dups} duplicates (max {worst_dup} copies of one seq)"
    );
    assert!(worst < Duration::from_secs(1), "ingest stalled: {worst:?}");
    if check == SubscriberCheck::EverySeq {
        let gone = missing(&seen, records);
        assert!(
            gone.is_empty(),
            "{} seqs missing at the subscriber, first {:?}",
            gone.len(),
            &gone[..gone.len().min(20)]
        );
    }
    writer.close().await.unwrap();
}

/// SIGKILL flaps (`docker kill`), no broker persistence. Proves only
/// publisher-side catch-up: the persisted position reaches the head with
/// every `seq` `PUBACK`ed and ingest never stalls. A killed broker drops its
/// subscriber's queue, so the subscriber count is printed, not asserted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak: needs a real Mosquitto and a broker flap loop"]
async fn kokonoe_broker_flap_soak() {
    run_soak("kokonoe-soak", SubscriberCheck::Informational).await;
}

/// Graceful flaps (`docker stop`/`start`) with Mosquitto persistence on and a
/// QoS 1 persistent-session subscriber. End to end: every `seq` in 1..=N
/// arrives at least once, none missing; duplicates counted and printed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak: needs a persistent Mosquitto and a graceful restart loop"]
async fn kokonoe_broker_graceful_restart_soak() {
    run_soak("kokonoe-soak-graceful", SubscriberCheck::EverySeq).await;
}
