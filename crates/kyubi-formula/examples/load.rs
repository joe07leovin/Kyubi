//! Load example: many machines over one 8-hour shift with the shipped packs, measured in
//! release: `cargo run --release -p kyubi-formula --example load -- 1000`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use kyubi_core::{
    Chain, ChannelAddress, DeviceId, EdgeId, LogId, MonoNs, PayloadEncoding, RawReading, Record,
    RunId, SourceChannel, TimestampMs,
};
use kyubi_formula::{Catalogue, Formulas, Instance, Settings, Source};
use kyubi_profiler::read::Feed;
use std::{path::PathBuf, sync::Arc, time::Instant};

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn channel(device: &str, tag: &str) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new(device).unwrap(),
        adapter: "simulator".into(),
        address: ChannelAddress::new(tag).unwrap(),
        encoding: PayloadEncoding::F64Be,
    }
}

fn main() {
    let machines: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1000);
    let settings: Settings =
        toml::from_str(&std::fs::read_to_string(repo("config/formula.toml")).unwrap()).unwrap();
    let bytes = std::fs::read(repo("rules-packs/default/pack.json")).unwrap();
    let units = kyubi_rules_lang::pack::Pack::parse(&bytes, bytes.len()).unwrap();
    let catalogue = Catalogue::load_dir(&repo("config/formulas"), &units, &settings).unwrap();
    let log = LogId::raw(EdgeId::new("edge-a").unwrap());
    let mut engine = Formulas::new(Arc::new(catalogue), settings, log.clone());
    let names = (0..machines).map(|i| format!("m{i}")).collect::<Vec<_>>();
    for name in &names {
        engine
            .bind(Instance {
                name: name.clone(),
                inputs: [
                    ("state", Source::Channel(channel(name, "state").id())),
                    ("total", Source::Channel(channel(name, "total").id())),
                    ("good", Source::Channel(channel(name, "good").id())),
                    ("energy", Source::Channel(channel(name, "energy").id())),
                    ("ideal_cycle", Source::Fixed(20.0)),
                ]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
                members: Vec::new(),
                ..Default::default()
            })
            .unwrap();
    }
    engine
        .bind(Instance {
            name: "line".into(),
            inputs: Default::default(),
            members: names.clone(),
            ..Default::default()
        })
        .unwrap();
    let mut chain = Chain::new(log);
    let shift = 19_700 * 86_400_000i64 + 6 * 3_600_000;
    // One reading per counter per minute, a state change every 30 minutes, one shift.
    let mut records = Vec::new();
    for minute in 0..480i64 {
        let at = shift + minute * 60_000;
        for name in &names {
            let mut put = |tag: &str, value: f64| {
                records.push(Record::RawPayload(RawReading {
                    channel: channel(name, tag),
                    payload: value.to_be_bytes().to_vec().into(),
                    run: RunId::new(1),
                    t_wall: TimestampMs::new(at),
                    t_origin: Some(TimestampMs::new(at)),
                    t_mono: MonoNs::new(0),
                    source_id: None,
                    source_quality: None,
                    late: None,
                }))
            };
            let made = (minute * 3) as f64;
            put("total", made);
            put("good", made * 0.97);
            put("energy", made * 0.25);
            if minute % 30 == 0 {
                put("state", if minute % 120 == 90 { 4.0 } else { 1.0 });
            }
        }
    }
    let envelopes = records
        .into_iter()
        .map(|r| chain.append(r).unwrap())
        .collect::<Vec<_>>();
    let readings = envelopes.len();
    let started = Instant::now();
    for envelope in &envelopes {
        engine.feed(envelope);
    }
    let feeding = started.elapsed();
    let close = chain
        .append(Record::RawPayload(RawReading {
            channel: channel(&names[0], "state"),
            payload: 1.0f64.to_be_bytes().to_vec().into(),
            run: RunId::new(1),
            t_wall: TimestampMs::new(shift + 8 * 3_600_000 + 300_000),
            t_origin: Some(TimestampMs::new(shift + 8 * 3_600_000 + 300_000)),
            t_mono: MonoNs::new(0),
            source_id: None,
            source_quality: None,
            late: None,
        }))
        .unwrap();
    let started = Instant::now();
    engine.feed(&close);
    let closing = started.elapsed();
    let results = engine.take();
    println!(
        "{machines} machines, {readings} readings: {:.0} readings/s ({:.0} ns each); \
         shift close: {} results in {:.1} ms ({:.1} us each)",
        readings as f64 / feeding.as_secs_f64(),
        feeding.as_nanos() as f64 / readings as f64,
        results.len(),
        closing.as_secs_f64() * 1000.0,
        closing.as_micros() as f64 / results.len().max(1) as f64,
    );
}
