//! Load of the learning engine per pack kind (rules 14), release build:
//!     cargo run --release -p kyubi-learning --example learning_load
//! Each shipped pack alone: readings fed per second through the shared follower's `Feed`, the
//! memory it declares, and for a model the time one training of a full window takes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use kyubi_core::{
    Chain, ChannelAddress, DeviceId, EdgeId, Envelope, LogId, MonoNs, PayloadEncoding, RawReading,
    Record, RunId, SourceChannel, TimestampMs,
};
use kyubi_learning::{Learning, LearningRecord, Pack};
use kyubi_profiler::read::Feed as _;
use std::{collections::HashMap, path::PathBuf, time::Instant};

const MOMENTS: usize = 200_000;

fn pack(id: &str) -> Pack {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../config/learning/{id}.toml"));
    Pack::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// One reading of each of the pack's words per second, related as a plant would relate them.
fn envelopes(words: &[String]) -> Vec<Envelope> {
    let mut chain = Chain::new(LogId::raw(EdgeId::new("edge-a").unwrap()));
    let mut out = Vec::with_capacity(MOMENTS * words.len());
    for i in 0..MOMENTS {
        let at = 1_800_000_000_000 + i as i64 * 1_000;
        let a = (i % 50) as f64;
        let b = ((i * 7) % 23) as f64 / 23.0;
        for (n, word) in words.iter().enumerate() {
            let value = match word.as_str() {
                "state" => f64::from(u8::from((i / 300) % 2 == 1 || a + 10.0 * b > 40.0)),
                "flow" | "power" => 0.02 * a * a + 2.0 * a + 30.0 * b + 1.0,
                _ if n == 0 => a,
                _ => b,
            };
            out.push(
                chain
                    .append(Record::RawPayload(RawReading {
                        channel: SourceChannel {
                            device: DeviceId::new("line-1").unwrap(),
                            adapter: "simulator".into(),
                            address: ChannelAddress::new(format!("D:{n}")).unwrap(),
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
                    }))
                    .unwrap(),
            );
        }
    }
    out
}

fn run(id: &str) {
    let pack = pack(id);
    let kind = format!("{:?}", pack.kind);
    let words: Vec<String> = pack.words().map(str::to_owned).collect();
    let bindings: HashMap<(String, String), String> = words
        .iter()
        .enumerate()
        .map(|(n, w)| (("line-1".to_owned(), format!("D:{n}")), w.clone()))
        .collect();
    let input = envelopes(&words);
    let mut engine = Learning::new(vec![pack], bindings, 5);
    let start = Instant::now();
    for envelope in &input {
        engine.feed(envelope);
    }
    let seconds = start.elapsed().as_secs_f64();
    let budget = engine.budget();
    let trained = {
        let start = Instant::now();
        match engine.train(id, 1_900_000_000_000) {
            Ok(version) => {
                let ms = start.elapsed().as_secs_f64() * 1e3;
                let samples = engine
                    .take()
                    .iter()
                    .find_map(|r| match r {
                        LearningRecord::TrainingRun(run) => Some(run.samples),
                        _ => None,
                    })
                    .unwrap_or_default();
                format!(
                    "; one training {ms:.0} ms on {samples} samples, held-out fit {:.3}",
                    version.score.held_out_fit
                )
            }
            Err(_) => String::new(),
        }
    };
    println!(
        "{id} ({kind}): {} readings in {:.3} s = {:.2} M readings/s ({:.0} ns each); budget {} bytes, {} samples{trained}",
        input.len(),
        seconds,
        input.len() as f64 / seconds / 1e6,
        seconds * 1e9 / input.len() as f64,
        budget.bytes,
        budget.samples,
    );
}

fn main() {
    for id in [
        "drive-behaviour",
        "pump-curve",
        "energy-per-machine",
        "trip-ahead",
        "soft-flow",
    ] {
        run(id);
    }
}
