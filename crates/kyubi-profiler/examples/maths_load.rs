//! Load of the maths engine per tag (rules 14), release build:
//!     cargo run --release -p kyubi-profiler --example maths_load
//! Row 1+2: one slow tag (1 reading/s) and many tags; row 3: one fast tag (1 kHz) with sweeps.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use kyubi_context::{behaviour::pattern_pack::Patterns, naming_pack::Selection};
use kyubi_core::{
    Chain, ChannelAddress, DeviceId, EdgeId, LogId, MonoNs, PayloadEncoding, RawReading, Record,
    RunId, SourceChannel, TimestampMs,
};
use kyubi_profiler::{
    Profiler, Settings,
    maths::{Maths, MathsSettings},
};
use kyubi_sealed_reader::Feed as _;
use std::{num::NonZeroUsize, path::PathBuf, sync::Arc, time::Instant};

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn maths() -> Maths {
    #[derive(serde::Deserialize)]
    struct File {
        profiler: Settings,
    }
    let text = std::fs::read_to_string(repo("config/naming-evidence.toml")).unwrap();
    let file: File = toml::from_str(text.split("[minimum_evidence]").next().unwrap()).unwrap();
    let settings: MathsSettings =
        toml::from_str(&std::fs::read_to_string(repo("config/maths.toml")).unwrap()).unwrap();
    let patterns = Patterns::load(
        &Selection {
            directory: Some(repo("context/patterns")),
            packs: vec!["process".into()],
        },
        NonZeroUsize::new(1 << 20).unwrap(),
    )
    .unwrap();
    Maths::new(
        Profiler::new(file.profiler, Arc::new(patterns)).unwrap(),
        settings,
    )
    .unwrap()
}

fn envelopes(tags: usize, per_tag: usize, step_ms: i64, wave: bool) -> Vec<kyubi_core::Envelope> {
    let mut chain = Chain::new(LogId::raw(EdgeId::new("edge-a").unwrap()));
    let mut out = Vec::with_capacity(tags * per_tag);
    for i in 0..per_tag {
        for tag in 0..tags {
            let t = i as f64 * step_ms as f64 / 1000.0;
            let value = if wave {
                (std::f64::consts::TAU * 50.0 * t).sin()
            } else {
                20.0 + ((i * 7 + tag * 13) % 11) as f64 * 0.01
            };
            out.push(
                chain
                    .append(Record::RawPayload(RawReading {
                        channel: SourceChannel {
                            device: DeviceId::new("line-1").unwrap(),
                            adapter: "simulator".into(),
                            address: ChannelAddress::new(format!("T-{tag}")).unwrap(),
                            encoding: PayloadEncoding::F64Be,
                        },
                        payload: value.to_be_bytes().to_vec().into(),
                        run: RunId::new(1),
                        t_wall: TimestampMs::new(i as i64 * step_ms),
                        t_origin: Some(TimestampMs::new(i as i64 * step_ms)),
                        t_mono: MonoNs::new(0),
                        source_id: None,
                        source_quality: None,
                        late: None,
                    }))
                    .unwrap(),
            );
        }
    }
    out
}

/// What the engine follows beyond rows 1-3 in a run.
#[derive(Clone, Copy, PartialEq)]
enum Rows {
    OneToThree,
    /// Every tag declared for poles (row 4).
    Poles,
    /// One balance per three tags (row 5): T-3k in, T-3k+1 out, T-3k+2 store.
    Balances,
}

fn balances(tags: usize) -> String {
    (0..tags / 3)
        .map(|b| {
            let term = |role: &str, tag: usize| {
                format!(
                    "[[balance.term]]\nrole = \"{role}\"\ndevice = \"line-1\"\naddress = \"T-{tag}\"\nunit = \"x\"\n"
                )
            };
            format!(
                "[[balance]]\nname = \"b{b}\"\nunit = \"x\"\nwindow_ms = 60000\ntolerance = 1000\n{}{}{}",
                term("in", 3 * b),
                term("out", 3 * b + 1),
                term("store", 3 * b + 2)
            )
        })
        .collect()
}

fn run(label: &str, tags: usize, per_tag: usize, step_ms: i64, wave: bool) {
    run_rows(label, tags, per_tag, step_ms, wave, Rows::OneToThree);
}

fn run_rows(label: &str, tags: usize, per_tag: usize, step_ms: i64, wave: bool, rows: Rows) {
    let input = envelopes(tags, per_tag, step_ms, wave);
    let mut engine = maths();
    match rows {
        Rows::OneToThree => {}
        Rows::Poles => {
            for tag in 0..tags {
                assert!(engine.declare_poles("line-1", &format!("T-{tag}")));
            }
        }
        Rows::Balances => {
            engine.declare_balances(&balances(tags)).unwrap();
        }
    }
    let start = Instant::now();
    let mut results = 0;
    for envelope in &input {
        engine.feed(envelope);
        results += engine.take().len();
    }
    let seconds = start.elapsed().as_secs_f64();
    let budget = engine.budget();
    let bytes = engine.profiler_bytes();
    println!(
        "{label}: {} readings in {:.3} s = {:.2} M readings/s ({:.0} ns each); results {results}; tags {tags}, bytes held {bytes} ({} per tag); budget {} bytes, sweep {}",
        input.len(),
        seconds,
        input.len() as f64 / seconds / 1e6,
        seconds * 1e9 / input.len() as f64,
        bytes / tags,
        budget.memory_bytes,
        budget.sweep_samples,
    );
    match rows {
        Rows::OneToThree => {}
        Rows::Poles => println!(
            "  poles: {} bytes per declared tag, {} windows not fitted",
            budget.pole_tag_bytes,
            engine.health().windows_not_fitted
        ),
        Rows::Balances => println!(
            "  balances: {} bytes for {} balances ({} each)",
            budget.balance_bytes,
            tags / 3,
            budget.balance_bytes / (tags / 3).max(1)
        ),
    }
}

fn main() {
    run("rows 1+2, one slow tag", 1, 1_000_000, 1000, false);
    run("rows 1+2, 20,000 tags", 20_000, 100, 1000, false);
    run(
        "rows 1-3, one fast tag at 1 kHz (50 Hz tone)",
        1,
        1_000_000,
        1,
        true,
    );
    run_rows(
        "rows 1-4, 1,000 tags declared for poles (shipped window and order)",
        1_000,
        2_560,
        100,
        false,
        Rows::Poles,
    );
    run_rows(
        "rows 1-3 + 5, 600 tags in 200 balances",
        600,
        1_200,
        1000,
        false,
        Rows::Balances,
    );
    // One sweep alone: the transform of the shipped window.
    let n = 256;
    let samples: Vec<f64> = (0..n)
        .map(|i| (std::f64::consts::TAU * 50.0 * i as f64 / 1000.0).sin())
        .collect();
    let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
    let rounds = 100_000;
    let start = Instant::now();
    for _ in 0..rounds {
        re.copy_from_slice(&samples);
        std::hint::black_box(kyubi_profiler::spectrum::strongest(
            &mut re, &mut im, 1000.0,
        ));
    }
    println!(
        "one sweep of {n} samples: {:.1} us",
        start.elapsed().as_secs_f64() * 1e6 / f64::from(rounds)
    );
}
