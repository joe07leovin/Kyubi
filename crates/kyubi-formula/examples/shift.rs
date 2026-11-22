//! One simulated shift through the shipped KPI packs (or your own folder of packs):
//! `cargo run -q -p kyubi-formula --example shift [packs-folder]`. Two machines and their line
//! (a group: every machine whose `work_centre` is `line-1`); prints every result the engine
//! hands out to be sealed, then why the line's first figure is what it is.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use kyubi_core::{
    Chain, ChannelAddress, DeviceId, EdgeId, LogId, MonoNs, PayloadEncoding, RawReading, Record,
    RunId, SourceChannel, TimestampMs,
};
use kyubi_formula::{Catalogue, FormulaRecord, Formulas, Instance, Outcome, Settings, Source};
use kyubi_profiler::read::Feed;
use std::{path::PathBuf, sync::Arc};

const H: i64 = 3_600_000;
const SHIFT: i64 = 19_700 * 24 * H + 6 * H;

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
    let packs = std::env::args()
        .nth(1)
        .map_or_else(|| repo("config/formulas"), PathBuf::from);
    let settings: Settings =
        toml::from_str(&std::fs::read_to_string(repo("config/formula.toml")).unwrap()).unwrap();
    let bytes = std::fs::read(repo("rules-packs/default/pack.json")).unwrap();
    let units = kyubi_rules_lang::pack::Pack::parse(&bytes, bytes.len()).unwrap();
    let catalogue = match Catalogue::load_dir(&packs, &units, &settings) {
        Ok(catalogue) => catalogue,
        Err(refused) => {
            println!("refused: {refused}");
            std::process::exit(1);
        }
    };
    let log = LogId::raw(EdgeId::new("edge-a").unwrap());
    let mut engine = Formulas::new(Arc::new(catalogue), settings, log.clone());
    for name in ["press-1", "press-2"] {
        engine
            .bind(Instance {
                name: name.into(),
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
                attributes: [("work_centre".to_owned(), "line-1".to_owned())].into(),
                ..Default::default()
            })
            .unwrap();
    }
    engine
        .bind(Instance {
            name: "line-1".into(),
            members_where: [("work_centre".to_owned(), "line-1".to_owned())].into(),
            ..Default::default()
        })
        .unwrap();
    let mut chain = Chain::new(log);
    let mut read = |engine: &mut Formulas, device: &str, tag: &str, at: i64, value: f64| {
        let envelope = chain
            .append(Record::RawPayload(RawReading {
                channel: channel(device, tag),
                payload: value.to_be_bytes().to_vec().into(),
                run: RunId::new(1),
                t_wall: TimestampMs::new(at),
                t_origin: Some(TimestampMs::new(at)),
                t_mono: MonoNs::new(0),
                source_id: None,
                source_quality: None,
                late: None,
            }))
            .unwrap();
        engine.feed(&envelope);
    };
    // press-1 runs, has a 30-minute fault and a planned hour off; press-2 stays idle.
    let end = SHIFT + 8 * H - 60_000;
    for (at, value) in [
        (SHIFT, 1.0),
        (SHIFT + 4 * H, 4.0),
        (SHIFT + 4 * H + H / 2, 1.0),
        (SHIFT + 6 * H, 3.0),
        (SHIFT + 7 * H, 1.0),
    ] {
        read(&mut engine, "press-1", "state", at, value);
    }
    for (tag, first, last) in [
        ("total", 1000.0, 2000.0),
        ("good", 900.0, 1850.0),
        ("energy", 500.0, 750.0),
    ] {
        read(&mut engine, "press-1", tag, SHIFT, first);
        read(&mut engine, "press-1", tag, end, last);
    }
    read(&mut engine, "press-2", "state", SHIFT, 2.0);
    for (tag, value) in [("total", 40.0), ("good", 40.0), ("energy", 90.0)] {
        read(&mut engine, "press-2", tag, SHIFT, value);
        read(&mut engine, "press-2", tag, end, value);
    }
    // The next shift's first reading moves event time past this one's end.
    read(
        &mut engine,
        "press-1",
        "state",
        SHIFT + 8 * H + 5 * 60_000,
        1.0,
    );
    for FormulaRecord::Result(r) in engine.take() {
        let figure = match &r.outcome {
            Outcome::Value { value, unit, .. } => format!("{value:.3} {unit}"),
            Outcome::Gap(why) => format!("gap: {why}"),
        };
        println!("{:<9} {:<17} {figure}", r.instance, r.formula);
    }
    // Why the line's figure is what it is: what it read, per member.
    if let Some(why) = engine.explain("line_oee", "line-1", SHIFT) {
        println!("why line-1 line_oee:");
        for b in &why.because {
            println!("  {} of {}: {}", b.name, b.of, b.what);
        }
    }
}
