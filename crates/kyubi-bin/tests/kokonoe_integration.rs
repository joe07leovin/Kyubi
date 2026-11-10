//! Kokonoe end to end (ADR 0018, M6 step 9): the real `kyubi run` against a
//! Mosquitto and an `opc-plc`, both in Docker; a subscriber sees what a
//! consumer sees. Every test but the fixture check is `#[ignore]`.
//!
//! ```text
//! cargo test -p kyubi-bin --test kokonoe_integration -- --ignored --nocapture --test-threads=1
//! ```
//!
//! One test: `... -- --ignored --nocapture <name>`. Needs Docker (images
//! `eclipse-mosquitto:2` and the pinned `opc-plc`); each test starts its own
//! broker, so nothing is left running. The independent Sparkplug decode is
//! `tools/kokonoe-sparkplug-check/` and is run against a broker while `run`
//! publishes.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../kyubi-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::time::Duration;

use common::kokonoe::{
    A, A_STATE, B, B_STATE, Broker, Collector, EDGE, Edge, GROUP, KokonoeCfg, NODE, Point, RANDOM,
    STATUS, STEP_UP, count, fresh_id, payload_seq, plant, retained, seqs, spb_count, status_count,
};
use common::process::kyubi;
use kyubi_core::SeqId;

const TAGS: [(&str, &str); 2] = [(STEP_UP, "u32be"), (RANDOM, "i32be")];
const ALL: [&str; 3] = ["kokonoe/#", "kokonoe-meta/#", "spBv1.0/#"];
const JSON_TREES: [&str; 2] = ["kokonoe/#", "kokonoe-meta/#"];
const PATIENCE: Duration = Duration::from_secs(90);
const SETTLE: Duration = Duration::from_millis(1_500);

const A_DEVICE: &str = "gis-pbg-salts-u200-tk-201";
const A_RECOVERY: &str = "kokonoe-meta/gis/pbg/salts/u200/tk-201/level/_recovery";
const A_META: &str = "kokonoe-meta/gis/pbg/salts/u200/tk-201/_meta";
const B_RECOVERY: &str = "kokonoe-meta/gis/pbg/salts/u200/p-101/speed/_recovery";
const B_META: &str = "kokonoe-meta/gis/pbg/salts/u200/p-101/_meta";

/// An edge with A and B mapped and Kokonoe on, and its broker.
fn edge_with(plc: std::net::SocketAddr, cfg: &KokonoeCfg) -> (Broker, Edge) {
    let broker = Broker::start();
    let edge = Edge::new(plc, broker.port());
    edge.write_config(&TAGS, cfg);
    edge.import(&[A, B]);
    (broker, edge)
}

fn stopped(run: &mut common::process::Process) {
    assert_eq!(run.terminate(), Some(0), "stderr: {}", run.stderr());
}

/// Blocks on a Docker call without stalling the runtime's other workers.
fn docker_step(step: impl FnOnce()) {
    tokio::task::block_in_place(step);
}

/// The fixture itself, without Docker: the config loads, the mapping imports
/// (twice, a rename) and names the points.
#[test]
fn the_fixture_config_and_mapping_import_and_name_the_points() {
    let edge = Edge::new("127.0.0.1:50000".parse().unwrap(), 1883);
    edge.write_config(&TAGS, &KokonoeCfg::default());
    edge.import(&[A, B]);
    let model = kyubi(&["model", "show", "--json", "--config", &edge.config()]);
    assert!(
        model.contains("tk-201") && model.contains("p-101"),
        "{model}"
    );
    edge.import(&[renamed(), B]);
    let model = kyubi(&["model", "show", "--json", "--config", &edge.config()]);
    assert!(
        model.contains("tk-202") && !model.contains("tk-201"),
        "{model}"
    );
}

/// A, moved to another equipment under another signal name.
fn renamed() -> Point {
    Point {
        equipment: "tk-202",
        signal: "fill-level",
        ..A
    }
}

/// 1. Live values appear on `kokonoe/` (JSON) and `spBv1.0/` (Sparkplug), with
/// the expected topics and fields.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: Mosquitto and opc-plc"]
async fn live_values_appear_on_both_trees() {
    let _limit = support::limit::time_limit_of(Duration::from_secs(300));
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };
    let (broker, edge) = edge_with(plc.addr(), &KokonoeCfg::default());
    let seen = Collector::start(broker.port(), &fresh_id("live"), &ALL, false);
    let mut run = edge.run();
    let ddata = format!("spBv1.0/{GROUP}/DDATA/{NODE}/{A_DEVICE}");
    seen.until(PATIENCE, "values on both trees", |m| {
        count(m, A_STATE) >= 2
            && count(m, B_STATE) >= 1
            && status_count(m, "online") == 1
            && spb_count(m, "NBIRTH") >= 1
            && spb_count(m, "DBIRTH") >= 2
            && count(m, &ddata) >= 1
    })
    .await;
    let all = seen.all();

    // JSON: the fields of ADR 0018 (Payload), all always present.
    let first = all.iter().find(|m| m.topic == A_STATE).unwrap().json();
    for key in [
        "schemaVersion",
        "value",
        "quality",
        "status",
        "sourceTime",
        "sourceTimePresent",
        "seq",
        "recordRef",
        "mappingVersion",
        "kind",
        "mapped",
        "source",
        "gap",
        "recovery",
    ] {
        assert!(first.get(key).is_some(), "no `{key}` in {first}");
    }
    let seq = first["seq"].as_u64().unwrap();
    assert_eq!(first["schemaVersion"], 1);
    assert!(first["value"].is_number(), "{first}");
    assert!(["good", "uncertain", "bad"].contains(&first["quality"].as_str().unwrap()));
    assert_eq!(first["recordRef"], format!("{EDGE}/raw#{seq}"));
    assert_eq!(first["mappingVersion"], 1);
    assert_eq!(first["mapped"], true);
    assert_eq!(first["source"], "live");
    assert!(
        first["gap"].is_null() && first["recovery"].is_null(),
        "{first}"
    );
    assert!(
        first["sourceTime"].as_str().unwrap().ends_with('Z'),
        "{first}"
    );
    let online = all.iter().find(|m| m.topic == STATUS).unwrap().json();
    assert_eq!(online["status"], "online");

    // What a new subscriber is handed: the latest value of each point and
    // the status, retained; nothing retained on Sparkplug.
    let kept = retained(broker.port(), &ALL, SETTLE).await;
    for topic in [A_STATE, B_STATE, STATUS] {
        assert!(
            kept.iter().any(|m| m.topic == topic),
            "{topic} not retained"
        );
    }
    assert!(
        kept.iter().all(|m| !m.topic.starts_with("spBv1.0/")),
        "Sparkplug is never retained"
    );

    // Sparkplug: NBIRTH with bdSeq, one DBIRTH per device, then DDATA.
    let nbirth = all
        .iter()
        .find(|m| m.topic == format!("spBv1.0/{GROUP}/NBIRTH/{NODE}"))
        .expect("NBIRTH");
    assert!(
        nbirth.payload.windows(5).any(|w| w == b"bdSeq"),
        "NBIRTH carries bdSeq"
    );
    for device in [A_DEVICE, "gis-pbg-salts-u200-p-101"] {
        let topic = format!("spBv1.0/{GROUP}/DBIRTH/{NODE}/{device}");
        assert!(count(&all, &topic) >= 1, "no {topic}");
    }
    assert!(
        all.iter()
            .filter(|m| m.topic.starts_with("spBv1.0/"))
            .all(|m| !m.payload.is_empty())
    );
    stopped(&mut run);
}

/// 2. A broker restart loses nothing: every `seq` the log published arrives
/// at least once; duplicates are counted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: Mosquitto and opc-plc"]
async fn a_broker_restart_loses_no_seq() {
    let _limit = support::limit::time_limit_of(Duration::from_secs(400));
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };
    let (broker, edge) = edge_with(plc.addr(), &KokonoeCfg::default());
    let seen = Collector::start(broker.port(), "kokonoe-it-persistent", &JSON_TREES, true);
    let mut run = edge.run();
    seen.until(PATIENCE, "values before the restart", |m| {
        count(m, A_STATE) >= 5
    })
    .await;
    docker_step(|| broker.stop());
    tokio::time::sleep(Duration::from_secs(6)).await;
    docker_step(|| broker.start_again());
    let before = count(&seen.all(), A_STATE);
    seen.until(PATIENCE, "values after the restart", |m| {
        count(m, A_STATE) >= before + 5 && status_count(m, "online") >= 2
    })
    .await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    stopped(&mut run);

    let expected = edge.published_seqs();
    seen.until(PATIENCE, "every published seq", |m| {
        let got = seqs(m);
        expected.iter().all(|s| got.contains_key(s))
    })
    .await;
    let got = seqs(&seen.all());
    let duplicates: u64 = got.values().map(|c| c - 1).sum();
    println!(
        "published {} seqs, subscriber saw {} distinct, {duplicates} duplicates",
        expected.len(),
        got.len()
    );
    seen.stop();
}

/// 3. A second `kyubi run` resumes from the persisted position: no gap in
/// `seq`, the birth is published again, and the log is not replayed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: Mosquitto and opc-plc"]
async fn a_restart_resumes_from_the_persisted_position() {
    let _limit = support::limit::time_limit_of(Duration::from_secs(400));
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };
    let (broker, edge) = edge_with(plc.addr(), &KokonoeCfg::default());
    let seen = Collector::start(broker.port(), &fresh_id("resume"), &ALL, false);
    let mut first = edge.run();
    seen.until(PATIENCE, "values from the first run", |m| {
        count(m, A_STATE) >= 5 && count(m, B_STATE) >= 3
    })
    .await;
    stopped(&mut first);
    let head = edge.head();
    for face in ["json", "sparkplug"] {
        assert_eq!(
            edge.position(face),
            Some(SeqId::new(head).unwrap()),
            "the {face} position is at the head after a clean stop"
        );
    }

    let mark = seen.all().len();
    let mut second = edge.run();
    seen.until(PATIENCE, "values past the old head", |m| {
        m[mark..]
            .iter()
            .any(|x| payload_seq(&x.topic, &x.payload).is_some_and(|s| s > head))
            && status_count(m, "online") >= 2
    })
    .await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    stopped(&mut second);

    let all = seen.all();
    let after = &all[mark..];
    // Birth again: `_status` online and an NBIRTH, one each, in this run.
    assert_eq!(
        status_count(after, "online"),
        1,
        "one birth in the second run"
    );
    assert_eq!(spb_count(after, "NBIRTH"), 1);
    // Resumed, not replayed: before the head, only the birth's republish of
    // each point's latest value (two points), never the log.
    let replayed = after
        .iter()
        .filter(|m| payload_seq(&m.topic, &m.payload).is_some_and(|s| s <= head))
        .count();
    println!("second run republished {replayed} messages at or below the old head {head}");
    assert!(replayed <= 2, "{replayed} old records republished");
    // No gap: every published seq of both runs arrived.
    let expected = edge.published_seqs();
    seen.until(PATIENCE, "every published seq", |m| {
        let got = seqs(m);
        expected.iter().all(|s| got.contains_key(s))
    })
    .await;
    seen.stop();
}

/// 4. Renaming a point clears its old retained topics in both trees and
/// publishes the new ones.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: Mosquitto and opc-plc"]
async fn a_mapping_change_clears_old_topics_in_both_trees() {
    let _limit = support::limit::time_limit_of(Duration::from_secs(400));
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };
    let (broker, edge) = edge_with(plc.addr(), &KokonoeCfg::default());
    let port = broker.port();
    let mut first = edge.run();
    let seen = Collector::start(port, &fresh_id("before"), &ALL, false);
    seen.until(PATIENCE, "A and B", |m| {
        count(m, A_STATE) >= 1 && count(m, B_STATE) >= 1
    })
    .await;
    // Kokonoe retains nothing in `kokonoe-meta/` but `_status`; plant what a
    // retained `_recovery` and `_meta` would be, so the clear is checked there.
    plant(port, A_RECOVERY, "stale").await;
    plant(port, A_META, "stale").await;
    stopped(&mut first);
    seen.stop();

    let moved = renamed();
    edge.import(&[moved, B]);
    let new_state = "kokonoe/gis/pbg/salts/u200/tk-202/fill-level/state";
    let seen = Collector::start(port, &fresh_id("after"), &ALL, false);
    let mut second = edge.run();
    seen.until(PATIENCE, "the renamed point", |m| count(m, new_state) >= 1)
        .await;
    let kept = retained(port, &JSON_TREES, SETTLE).await;
    for old in [A_STATE, A_RECOVERY, A_META] {
        assert!(kept.iter().all(|m| m.topic != old), "{old} was not cleared");
    }
    for new in [new_state, B_STATE] {
        assert!(kept.iter().any(|m| m.topic == new), "{new} not retained");
    }
    let latest = kept.iter().find(|m| m.topic == new_state).unwrap().json();
    assert_eq!(latest["mappingVersion"], 2, "{latest}");
    // Sparkplug: the new device is born under the new names.
    assert!(
        seen.all().iter().any(|m| m.topic.contains("DBIRTH")
            && m.topic.ends_with("gis-pbg-salts-u200-tk-202")
            && m.payload.windows(10).any(|w| w == b"fill-level")),
        "no DBIRTH for the renamed point"
    );
    stopped(&mut second);
    seen.stop();
}

/// 5. A source outage: a gap on `state`, the recovery on `_recovery` after
/// the backfill attempt, and the retained value is not rewound.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: Mosquitto and opc-plc"]
async fn a_source_outage_shows_a_gap_then_a_recovery_without_rewinding_the_view() {
    let _limit = support::limit::time_limit_of(Duration::from_secs(600));
    let Some(plc) = support::opc_plc::private() else {
        return;
    };
    let (broker, edge) = edge_with(plc.addr(), &KokonoeCfg::default());
    let seen = Collector::start(broker.port(), &fresh_id("outage"), &JSON_TREES, false);
    let mut run = edge.run();
    seen.until(PATIENCE, "values before the outage", |m| {
        count(m, A_STATE) >= 3
    })
    .await;
    docker_step(|| plc.stop());
    seen.until(PATIENCE, "a gap on A's state", |m| {
        m.iter()
            .any(|x| x.topic == A_STATE && x.json()["gap"].is_object())
    })
    .await;
    docker_step(|| plc.start());
    // `opc-plc` keeps no history, so the link says NotRecoverable.
    seen.until(Duration::from_secs(180), "the recovery", |m| {
        m.iter().any(|x| {
            x.topic == A_RECOVERY && x.json()["recovery"]["outcome"]["kind"] == "notRecoverable"
        })
    })
    .await;
    let all = seen.all();
    let gap = all
        .iter()
        .find(|m| m.topic == A_STATE && m.json()["gap"].is_object())
        .unwrap()
        .json();
    assert!(gap["value"].is_null() && gap["quality"] == "bad", "{gap}");
    assert!(["disconnected", "silence"].contains(&gap["gap"]["cause"].as_str().unwrap()));
    let link = all.iter().find(|m| m.topic == A_RECOVERY).unwrap().json();
    assert_eq!(link["recovery"]["gapRecord"], gap["recordRef"], "{link}");

    // A live value after the gap, then the retained one: not the gap, not older.
    let gap_seq = gap["seq"].as_u64().unwrap();
    seen.until(PATIENCE, "a live value after the gap", |m| {
        m.iter().any(|x| {
            x.topic == A_STATE
                && x.json()["seq"].as_u64() > Some(gap_seq)
                && x.json()["gap"].is_null()
        })
    })
    .await;
    let known = seen.all();
    let newest = known
        .iter()
        .filter(|m| m.topic == A_STATE)
        .filter_map(|m| m.json()["seq"].as_u64())
        .max()
        .unwrap();
    let newest_time = known
        .iter()
        .filter(|m| m.topic == A_STATE)
        .filter_map(|m| m.json()["sourceTime"].as_str().map(str::to_owned))
        .max()
        .unwrap();
    let kept = retained(broker.port(), &[A_STATE], SETTLE).await;
    let latest = kept.first().expect("A's state is retained").json();
    assert!(
        latest["gap"].is_null(),
        "the retained value is the gap: {latest}"
    );
    assert!(
        latest["seq"].as_u64().unwrap() >= newest,
        "rewound: {latest}"
    );
    assert!(
        latest["sourceTime"].as_str().unwrap() >= newest_time.as_str(),
        "{latest}"
    );
    stopped(&mut run);
    seen.stop();
}

/// 6. A clean stop: `_status` offline and NDEATH exactly once each (no copy
/// from the broker's will), in time; and with a hung broker `run` still exits
/// within the stated bound.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: Mosquitto and opc-plc"]
async fn a_clean_shutdown_goes_offline_once_and_a_hung_broker_cannot_hold_run() {
    let _limit = support::limit::time_limit_of(Duration::from_secs(400));
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };

    // Healthy broker: one offline, one NDEATH, quickly.
    let timeout_ms = 3_000;
    let (broker, edge) = edge_with(plc.addr(), &KokonoeCfg::default());
    let seen = Collector::start(broker.port(), &fresh_id("down"), &ALL, false);
    let mut run = edge.run();
    seen.until(PATIENCE, "the birth", |m| {
        status_count(m, "online") == 1 && spb_count(m, "NBIRTH") == 1
    })
    .await;
    let (code, took) = run.terminate_timed(Duration::from_secs(60));
    assert_eq!(code, Some(0), "stderr: {}", run.stderr());
    let healthy = Duration::from_millis(timeout_ms) + Duration::from_secs(5);
    assert!(
        took <= healthy,
        "a clean stop took {took:?}, over {healthy:?}"
    );
    // A will fires the moment the broker sees an unclean close; give it time.
    tokio::time::sleep(Duration::from_secs(4)).await;
    let all = seen.all();
    assert_eq!(status_count(&all, "offline"), 1, "one _status offline");
    assert_eq!(spb_count(&all, "NDEATH"), 1, "one NDEATH");
    println!("clean stop took {took:?}");
    seen.stop();
    drop(broker);

    // Hung broker (docker pause: sockets open, nothing answered). The bound:
    // the drain (t) and the offline ack (t), each at most the shutdown
    // timeout, the disconnect flush (2 s), and 3 s for the rest of `run`.
    let t = Duration::from_millis(2_000);
    let cfg = KokonoeCfg {
        shutdown_ms: 2_000,
        ..KokonoeCfg::default()
    };
    let (broker, edge) = edge_with(plc.addr(), &cfg);
    let seen = Collector::start(broker.port(), &fresh_id("hung"), &ALL, false);
    let mut run = edge.run();
    seen.until(PATIENCE, "the birth", |m| status_count(m, "online") == 1)
        .await;
    docker_step(|| broker.pause());
    tokio::time::sleep(Duration::from_secs(2)).await;
    let bound = t + t + Duration::from_secs(2) + Duration::from_secs(3);
    let (code, took) = run.terminate_timed(bound + Duration::from_secs(30));
    println!("hung broker: run exited in {took:?} (bound {bound:?})");
    assert!(
        took <= bound,
        "run took {took:?} with a hung broker, bound {bound:?}"
    );
    assert_eq!(code, Some(0), "stderr: {}", run.stderr());
    docker_step(|| broker.unpause());
    seen.stop();
}

/// 7. Narrowing: B leaves the published set (allow list, or a deny entry);
/// B's retained topics in `kokonoe/` and `kokonoe-meta/` are cleared, A's remain.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Docker: Mosquitto and opc-plc"]
async fn narrowing_clears_b_by_allow_list_and_by_deny_entry() {
    let _limit = support::limit::time_limit_of(Duration::from_secs(600));
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };
    narrow(plc.addr(), "allow").await;
    narrow(plc.addr(), "deny").await;
}

async fn narrow(plc: std::net::SocketAddr, how: &str) {
    let (broker, edge) = edge_with(plc, &KokonoeCfg::default());
    let port = broker.port();
    // Kokonoe retains nothing in `kokonoe-meta/` but `_status`; plant B's `_meta`
    // and `_recovery` so the clear is checked in that tree too.
    plant(port, B_META, "stale").await;
    plant(port, B_RECOVERY, "stale").await;
    let seen = Collector::start(port, &fresh_id("narrow-1"), &ALL, false);
    let mut first = edge.run();
    seen.until(PATIENCE, "A and B published", |m| {
        count(m, A_STATE) >= 1 && count(m, B_STATE) >= 1 && status_count(m, "online") == 1
    })
    .await;
    stopped(&mut first);
    seen.stop();
    let before = retained(port, &JSON_TREES, SETTLE).await;
    for topic in [A_STATE, B_STATE, B_META, B_RECOVERY] {
        assert!(
            before.iter().any(|m| m.topic == topic),
            "{how}: {topic} not retained before"
        );
    }

    let narrowed = match how {
        "allow" => KokonoeCfg {
            allow: vec!["gis/pbg/salts/u200/tk-201"],
            ..KokonoeCfg::default()
        },
        _ => KokonoeCfg {
            deny: vec!["gis/pbg/salts/u200/p-101"],
            ..KokonoeCfg::default()
        },
    };
    edge.write_config(&TAGS, &narrowed);
    let seen = Collector::start(port, &fresh_id("narrow-2"), &ALL, false);
    let mut second = edge.run();
    seen.until(PATIENCE, "the second birth", |m| {
        status_count(m, "online") == 1 && count(m, A_STATE) >= 1
    })
    .await;
    let after = retained(port, &JSON_TREES, SETTLE).await;
    assert!(
        after.iter().all(|m| !m.topic.contains("/p-101/")),
        "{how}: B left retained: {:?}",
        after.iter().map(|m| &m.topic).collect::<Vec<_>>()
    );
    for topic in [A_STATE, STATUS] {
        assert!(
            after.iter().any(|m| m.topic == topic),
            "{how}: {topic} gone"
        );
    }
    // A new subscriber to B's branches receives nothing.
    let for_b = retained(
        port,
        &[
            "kokonoe/gis/pbg/salts/u200/p-101/#",
            "kokonoe-meta/gis/pbg/salts/u200/p-101/#",
        ],
        SETTLE,
    )
    .await;
    assert!(for_b.is_empty(), "{how}: a new subscriber got {for_b:?}");
    stopped(&mut second);
    seen.stop();
}
