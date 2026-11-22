#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_core::{
    Chain, ChannelAddress, DeviceId, EdgeId, LogId, MonoNs, PayloadEncoding, RawReading, Record,
    RunId, SourceChannel, TimestampMs,
};

fn reading(device: &str, address: &str, value: f64, at: i64) -> Record {
    Record::RawPayload(RawReading {
        channel: SourceChannel {
            device: DeviceId::new(device).unwrap(),
            adapter: "simulator".into(),
            address: ChannelAddress::new(address).unwrap(),
            encoding: PayloadEncoding::F64Be,
        },
        payload: value.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(at),
        t_origin: Some(TimestampMs::new(at)),
        t_mono: MonoNs::new(0),
        source_id: None,
        source_quality: None,
        late: None,
    })
}

fn packs() -> Vec<Pack> {
    ["drive-behaviour", "pump-curve", "energy-per-machine"]
        .iter()
        .map(|id| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../config/learning/{id}.toml"));
            Pack::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
        })
        .collect()
}

fn bindings() -> HashMap<(String, String), String> {
    [
        ("D:1", "state"),
        ("D:2", "frequency"),
        ("D:3", "speed"),
        ("D:4", "flow"),
        ("D:5", "load"),
        ("D:6", "power"),
    ]
    .iter()
    .map(|(a, w)| (("drive-1".to_owned(), (*a).to_owned()), (*w).to_owned()))
    .collect()
}

/// A day of a drive: running and stopped in turns, speed, flow on its curve, power from speed
/// and load.
fn day(chain: &mut Chain) -> Vec<Envelope> {
    let mut out = Vec::new();
    for i in 0..3_000_i64 {
        let at = 1_800_000_000_000 + i * 1_000;
        let running = (i / 300) % 2 == 1;
        let wobble = (i % 7) as f64 * 0.1 - 0.3;
        let speed = (i % 50) as f64;
        let load = ((i * 7) % 23) as f64 / 23.0;
        for record in [
            reading("drive-1", "D:1", f64::from(u8::from(running)), at),
            reading(
                "drive-1",
                "D:2",
                if running { 50.0 } else { 0.0 } + wobble,
                at,
            ),
            reading("drive-1", "D:3", speed, at),
            reading("drive-1", "D:4", 0.02 * speed * speed + 1.0, at),
            reading("drive-1", "D:5", load, at),
            reading("drive-1", "D:6", 2.0 * speed + 30.0 * load + 5.0, at),
        ] {
            out.push(chain.append(record).unwrap());
        }
    }
    out
}

fn sealed(chain: &mut Chain, records: Vec<LearningRecord>) -> Vec<Envelope> {
    records
        .iter()
        .map(|r| chain.append(Record::of(r).unwrap()).unwrap())
        .collect()
}

#[test]
fn ranges_curves_and_a_model_are_learned_and_a_model_is_used_only_once_approved() {
    let mut chain = Chain::new(LogId::raw(EdgeId::new("edge-a").unwrap()));
    let mut engine = Learning::new(packs(), bindings(), 5);
    for e in day(&mut chain) {
        engine.feed(&e);
    }
    let look = engine.look();
    // (1) The drive's frequency has one range running and one stopped.
    let ranges: Vec<_> = look[0]
        .ranges
        .iter()
        .filter(|r| r.input == "frequency")
        .map(|r| (r.state, r.stats.mean.round()))
        .collect();
    assert_eq!(ranges, vec![(0, 0.0), (1, 50.0)]);
    assert_eq!(
        look[0].outside, 0,
        "steady data is never outside its own range"
    );
    // (2) Flow against speed is the quadratic it was made from.
    let (fit, bins) = look[1].curve.clone().unwrap();
    assert!((fit.c - 0.02).abs() < 1e-6 && fit.r2 > 0.999_999, "{fit:?}");
    assert!(!bins.is_empty());
    // (3) A version is trained, with its run.
    let model = engine.train("energy-per-machine", 42).unwrap();
    assert_eq!(model.version, 1);
    assert!(model.score.held_out_fit > 0.99, "{:?}", model.score);
    assert!(matches!(
        engine.train("pump-curve", 42),
        Err(Refused::NotTrained(NotTrained::NotAModel))
    ));
    // (4) No rule may use it before a person approves it.
    assert_eq!(engine.usable(&model.id).unwrap_err(), Refused::NotApproved);
    engine.decide(&model.id, true, "j.engineer", 43).unwrap();
    assert_eq!(
        engine.decide(&model.id, false, "someone", 44),
        Err(Refused::AlreadyDecided)
    );
    assert!((engine.usable(&model.id).unwrap().predict(&[10.0, 0.5]) - 40.0).abs() < 0.5);
    assert_eq!(
        engine.decide("nope", true, "x", 1),
        Err(Refused::UnknownModel)
    );
    let records = engine.take();
    assert_eq!(records.len(), 3, "a version, its run and its decision");
    assert!(engine.take().is_empty());

    // Rebuilt from the log (readings and the sealed results): the same versions and decisions.
    let mut sealed_results = sealed(&mut chain, records);
    let mut rebuilt = Learning::new(packs(), bindings(), 5);
    let mut chain2 = Chain::new(LogId::raw(EdgeId::new("edge-a").unwrap()));
    let mut all = day(&mut chain2);
    all.append(&mut sealed_results);
    for e in &all {
        rebuilt.feed(e);
    }
    assert_eq!(rebuilt.usable(&model.id).unwrap().id, model.id);
    assert_eq!(rebuilt.look()[2].versions.len(), 1);
    assert_eq!(rebuilt.checkpoint(), Some(all.last().unwrap().id().get()));
}

#[test]
fn a_refused_version_is_never_used_and_versions_are_capped() {
    let mut chain = Chain::new(LogId::raw(EdgeId::new("edge-a").unwrap()));
    let mut engine = Learning::new(packs(), bindings(), 2);
    for e in day(&mut chain) {
        engine.feed(&e);
    }
    let first = engine.train("energy-per-machine", 1).unwrap();
    engine.decide(&first.id, false, "j.engineer", 2).unwrap();
    assert_eq!(engine.usable(&first.id).unwrap_err(), Refused::NotApproved);
    // Packs with other seeds give other versions; the oldest beyond the cap goes.
    for at in 3..6 {
        let _ = engine.train("energy-per-machine", at).unwrap();
    }
    assert_eq!(engine.look()[2].versions.len(), 2);
    assert_eq!(
        engine.train("no-such-pack", 1).unwrap_err(),
        Refused::UnknownPack
    );
    assert!(engine.budget().bytes > 0 && engine.budget().packs == 3);
}
