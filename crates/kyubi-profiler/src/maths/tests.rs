#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::profile::Settings;
use kyubi_context::{behaviour::pattern_pack::Patterns, naming_pack::Selection};
use kyubi_core::{
    Chain, ChannelAddress, DeviceId, EdgeId, LogId, MonoNs, PayloadEncoding, RawReading, RunId,
    SourceChannel, SourceQuality, TimestampMs,
};
use std::{num::NonZeroUsize, path::PathBuf, sync::Arc};

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// The shipped profiler settings and pattern pack, so the tests prove what a site starts with.
pub(super) fn maths() -> Maths {
    #[derive(serde::Deserialize)]
    struct File {
        profiler: Settings,
    }
    let text = std::fs::read_to_string(repo("config/naming-evidence.toml")).unwrap();
    let text = text.split("[minimum_evidence]").next().unwrap();
    let file: File = toml::from_str(text).unwrap();
    let maths: MathsSettings =
        toml::from_str(&std::fs::read_to_string(repo("config/maths.toml")).unwrap()).unwrap();
    let budget = NonZeroUsize::new(1 << 20).unwrap();
    let patterns = Patterns::load(
        &Selection {
            directory: Some(repo("context/patterns")),
            packs: vec!["process".into()],
        },
        budget,
    )
    .unwrap();
    Maths::new(
        Profiler::new(file.profiler, Arc::new(patterns)).unwrap(),
        maths,
    )
    .unwrap()
}

/// Deterministic white noise: normal, from a fixed seed (Box-Muller over a 64-bit LCG).
pub(super) struct Noise(u64);
impl Noise {
    pub(super) fn new() -> Self {
        Self(0x9e37_79b9_7f4a_7c15)
    }
    fn uniform(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }
    pub(super) fn next(&mut self) -> f64 {
        let (a, b) = (self.uniform(), self.uniform());
        (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    }
}

pub(super) struct Line {
    chain: Chain,
    pub(super) results: Vec<MathsRecord>,
}

impl Line {
    pub(super) fn new() -> Self {
        Self {
            chain: Chain::new(LogId::raw(EdgeId::new("edge-a").unwrap())),
            results: Vec::new(),
        }
    }
    /// Seal one reading and feed it; returns its record id.
    pub(super) fn read(
        &mut self,
        maths: &mut Maths,
        tag: &str,
        at_ms: i64,
        value: f64,
        bad: bool,
    ) -> u64 {
        let envelope = self
            .chain
            .append(Record::RawPayload(RawReading {
                channel: SourceChannel {
                    device: DeviceId::new("line-1").unwrap(),
                    adapter: "simulator".into(),
                    address: ChannelAddress::new(tag).unwrap(),
                    encoding: PayloadEncoding::F64Be,
                },
                payload: value.to_be_bytes().to_vec().into(),
                run: RunId::new(1),
                t_wall: TimestampMs::new(at_ms),
                t_origin: Some(TimestampMs::new(at_ms)),
                t_mono: MonoNs::new(0),
                source_id: None,
                source_quality: bad.then_some(SourceQuality {
                    class: QualityClass::Bad,
                    native: None,
                }),
                late: None,
            }))
            .unwrap();
        maths.feed(&envelope);
        self.results.extend(maths.take());
        envelope.id().get()
    }
}

fn verdicts(results: &[MathsRecord]) -> Vec<&ReadingVerdict> {
    results
        .iter()
        .filter_map(|r| match r {
            MathsRecord::ReadingVerdict(v) => Some(v),
            _ => None,
        })
        .collect()
}
fn onsets(results: &[MathsRecord]) -> Vec<&ChangeOnset> {
    results
        .iter()
        .filter_map(|r| match r {
            MathsRecord::ChangeOnset(v) => Some(v),
            _ => None,
        })
        .collect()
}
fn sweeps(results: &[MathsRecord]) -> Vec<&SpectrumVerdict> {
    results
        .iter()
        .filter_map(|r| match r {
            MathsRecord::SpectrumVerdict(v) => Some(v),
            _ => None,
        })
        .collect()
}

#[test]
fn white_noise_raises_nothing() {
    let (mut maths, mut line, mut noise) = (maths(), Line::new(), Noise::new());
    for i in 0..20_000 {
        line.read(
            &mut maths,
            "FT-7",
            i * 1000,
            20.0 + 0.1 * noise.next(),
            false,
        );
    }
    assert_eq!(line.results, vec![], "noise alone must not alarm");
}

#[test]
fn a_spike_is_one_provisional_verdict_naming_its_record_and_no_change() {
    let (mut maths, mut line, mut noise) = (maths(), Line::new(), Noise::new());
    let mut spike = 0;
    for i in 0..4_000 {
        let value = if i == 2_000 {
            25.0
        } else {
            20.0 + 0.1 * noise.next()
        };
        let seq = line.read(&mut maths, "FT-7", i * 1000, value, false);
        if i == 2_000 {
            spike = seq;
        }
    }
    let found = verdicts(&line.results);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(Findings(found[0].findings).has(Findings::SPIKE));
    assert_eq!(
        (found[0].from_seq, found[0].to_seq, found[0].readings),
        (spike, spike, 1)
    );
    assert_eq!(
        onsets(&line.results),
        Vec::<&ChangeOnset>::new(),
        "a lone spike is not a change"
    );
}

#[test]
fn a_step_is_one_change_onset_up_at_the_step() {
    let (mut maths, mut line, mut noise) = (maths(), Line::new(), Noise::new());
    let mut step = 0;
    for i in 0..6_000 {
        let value = if i < 3_000 { 20.0 } else { 25.0 } + 0.1 * noise.next();
        let seq = line.read(&mut maths, "PT-101", i * 1000, value, false);
        if i == 3_000 {
            step = seq;
        }
    }
    let found = onsets(&line.results);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].rise);
    assert!(
        (step..=step + 2).contains(&found[0].seq),
        "onset {} for a step at {step}",
        found[0].seq
    );
    // The step's first readings look like spikes until the change is seen: provisional.
    assert!(
        verdicts(&line.results)
            .iter()
            .all(|v| v.readings <= 2 && v.from_seq >= step)
    );
}

#[test]
fn a_50_hz_tone_sampled_at_1_khz_is_found_in_a_sealed_window() {
    let (mut maths, mut line, mut noise) = (maths(), Line::new(), Noise::new());
    let window = maths.budget().sweep_samples as u64;
    let mut seqs = Vec::new();
    for i in 0..5_000_i64 {
        let t = i as f64 / 1000.0;
        let value = (std::f64::consts::TAU * 50.0 * t).sin() + 0.05 * noise.next();
        seqs.push(line.read(&mut maths, "VIB-3", i, value, false));
    }
    let found = sweeps(&line.results);
    assert!(!found.is_empty());
    for sweep in &found {
        let resolution = 1000.0 / window as f64;
        assert!((sweep.hz - 50.0).abs() <= resolution, "{}", sweep.hz);
        assert!(sweep.share > 0.8, "{}", sweep.share);
        assert_eq!(sweep.to_seq - sweep.from_seq + 1, window);
        assert_eq!(u64::from(sweep.readings), window);
        assert!(seqs.contains(&sweep.from_seq) && seqs.contains(&sweep.to_seq));
        assert_eq!(sweep.to_ms - sweep.from_ms, window as i64 - 1);
    }
}

#[test]
fn quality_units_rate_and_declared_range_are_each_said_once_per_run() {
    let (mut maths, mut line) = (maths(), Line::new());
    maths.declare_unit("line-1", "LIC-1", "%");
    maths.declare_limits("line-1", "TT-4", 0.0, 80.0);
    for i in 0..100 {
        line.read(&mut maths, "LIC-1", i * 1000, 50.0 + (i % 3) as f64, false);
        line.read(&mut maths, "TT-4", i * 1000, 60.0 + (i % 3) as f64, false);
    }
    // Bad quality: three readings, one verdict.
    for i in 100..103 {
        line.read(&mut maths, "LIC-1", i * 1000, 50.0, true);
    }
    line.read(&mut maths, "LIC-1", 103_000, 50.0, false);
    // A level over 100 % is outside what its unit allows.
    line.read(&mut maths, "LIC-1", 104_000, 120.0, false);
    line.read(&mut maths, "LIC-1", 105_000, 50.0, false);
    // Over the declared limit.
    line.read(&mut maths, "TT-4", 100_000, 95.0, false);
    line.read(&mut maths, "TT-4", 101_000, 61.0, false);
    // A ten-second gap in a one-second tag.
    line.read(&mut maths, "TT-4", 111_000, 61.0, false);
    line.read(&mut maths, "TT-4", 112_000, 61.0, false);
    let found = verdicts(&line.results);
    let has = |tag: &str, flag: u8| {
        found
            .iter()
            .any(|v| v.address == tag && Findings(v.findings).has(flag))
    };
    assert!(has("LIC-1", Findings::BAD_QUALITY));
    assert_eq!(
        found
            .iter()
            .find(|v| Findings(v.findings).has(Findings::BAD_QUALITY))
            .unwrap()
            .readings,
        3
    );
    assert!(has("LIC-1", Findings::OUT_OF_UNIT));
    assert!(has("TT-4", Findings::OUT_OF_RANGE));
    assert!(has("TT-4", Findings::OFF_RATE));
}

#[test]
fn results_are_sealed_and_read_back_as_named_kinds() {
    let records = [
        MathsRecord::ReadingVerdict(ReadingVerdict {
            device: "d".into(),
            address: "a".into(),
            findings: Findings::SPIKE,
            from_seq: 4,
            to_seq: 4,
            from_ms: 9,
            to_ms: 9,
            readings: 1,
        }),
        MathsRecord::ChangeOnset(ChangeOnset {
            device: "d".into(),
            address: "a".into(),
            seq: 7,
            at_ms: 10,
            rise: true,
        }),
        MathsRecord::PoleVerdict(PoleVerdict {
            device: "d".into(),
            address: "a".into(),
            from_seq: 1,
            to_seq: 256,
            from_ms: 0,
            to_ms: 25_500,
            readings: 256,
            poles: vec![(0.99, 0.5), (0.99, -0.5), (0.2, 0.0)],
            radius: 0.99,
            damping: 0.02,
            natural_hz: 0.8,
            state: poles::PoleState::Near,
        }),
        MathsRecord::BalanceVerdict(BalanceVerdict {
            name: "tank 1 water".into(),
            unit: "m3/s".into(),
            tags: vec!["d/FT-101".into(), "d/LT-100".into()],
            from_ms: 0,
            to_ms: 60_000,
            from_seq: 3,
            to_seq: 900,
            inflow: 0.01,
            outflow: 0.0083,
            stored: 0.0007,
            residual: 0.001,
            allowed: 0.0005,
            state: balance::BalanceState::Off,
            reason: String::new(),
        }),
        MathsRecord::SpectrumVerdict(SpectrumVerdict {
            device: "d".into(),
            address: "a".into(),
            from_seq: 1,
            to_seq: 256,
            from_ms: 0,
            to_ms: 255,
            readings: 256,
            hz: 50.78125,
            share: 0.97,
            on_change: false,
        }),
    ];
    let mut chain = Chain::new(LogId::raw(EdgeId::new("edge-a").unwrap()));
    for record in records {
        let sealed = chain.append(Record::of(&record).unwrap()).unwrap();
        let bytes = sealed.to_bytes();
        let back = kyubi_core::Envelope::decode(&bytes).unwrap();
        assert!(owners()[0].owns(&back.record().kind()));
        assert_eq!(back.open::<MathsRecord>().unwrap().unwrap(), record);
    }
    let bad = MathsRecord::ChangeOnset(ChangeOnset {
        device: String::new(),
        address: "a".into(),
        seq: 1,
        at_ms: 1,
        rise: false,
    });
    assert!(Record::of(&bad).is_err());
}

#[test]
fn the_look_budget_and_checkpoint_answer() {
    let (mut maths, mut line) = (maths(), Line::new());
    maths.declare_limits("line-1", "TT-4", 0.0, 80.0);
    let seq = line.read(&mut maths, "TT-4", 0, 95.0, false);
    assert_eq!(maths.checkpoint(), Some(seq));
    let look = maths.look("line-1", "TT-4", 0).unwrap();
    assert!(Findings(look.open.unwrap().findings).has(Findings::OUT_OF_RANGE));
    let budget = maths.budget();
    assert!(
        budget.memory_bytes > 0 && budget.max_results > 0 && budget.sweep_samples.is_power_of_two()
    );
    assert!(maths.look("line-1", "unknown", 0).is_none());
}

/// A second-order oscillation with poles at radius `r`, angle `theta`, driven by white noise.
struct Oscillator {
    noise: Noise,
    x: [f64; 2],
}
impl Oscillator {
    fn new() -> Self {
        Self {
            noise: Noise::new(),
            x: [0.0; 2],
        }
    }
    fn next(&mut self, r: f64, theta: f64) -> f64 {
        let v = 2.0 * r * theta.cos() * self.x[0] - r * r * self.x[1] + self.noise.next();
        self.x = [v, self.x[0]];
        v
    }
}

fn pole_verdicts(results: &[MathsRecord]) -> Vec<&PoleVerdict> {
    results
        .iter()
        .filter_map(|r| match r {
            MathsRecord::PoleVerdict(v) => Some(v),
            _ => None,
        })
        .collect()
}

/// Feed `windows` windows of the oscillator at 10 readings a second; returns the time after.
fn oscillate(
    maths: &mut Maths,
    line: &mut Line,
    o: &mut Oscillator,
    from_ms: i64,
    windows: usize,
    r: f64,
    theta: f64,
) -> i64 {
    let n = windows * maths.settings.poles.window;
    for i in 0..n {
        line.read(
            maths,
            "PT-7",
            from_ms + 100 * i as i64,
            20.0 + o.next(r, theta),
            false,
        );
    }
    from_ms + 100 * n as i64
}

#[test]
fn ar_poles_are_recovered_and_a_damped_loop_raises_nothing() {
    let (mut maths, mut line, mut o) = (maths(), Line::new(), Oscillator::new());
    assert!(maths.declare_poles("line-1", "PT-7"));
    oscillate(&mut maths, &mut line, &mut o, 0, 4, 0.9, 0.5);
    assert!(pole_verdicts(&line.results).is_empty());
    let look = maths.pole_look("line-1", "PT-7").unwrap();
    let fit = look.last.unwrap().unwrap();
    assert!((fit.radius - 0.9).abs() < 0.03, "{fit:?}");
    let angle = fit.poles[0].1.abs();
    assert!((angle - 0.5).abs() < 0.05, "{fit:?}");
    // 0.5 rad a reading at 10 readings a second, from the continuous pole.
    let hz = ((0.9_f64.ln() * 10.0).hypot(5.0)) / std::f64::consts::TAU;
    assert!((fit.natural_hz - hz).abs() < 0.05 * hz, "{fit:?} vs {hz}");
    assert!(fit.damping > 0.1 && fit.damping < 0.4, "{fit:?}");
}

#[test]
fn white_noise_never_flags_a_pole() {
    let (mut maths, mut line, mut noise) = (maths(), Line::new(), Noise::new());
    maths.declare_poles("line-1", "PT-7");
    for i in 0..(40 * maths.settings.poles.window) {
        line.read(
            &mut maths,
            "PT-7",
            100 * i as i64,
            50.0 + noise.next(),
            false,
        );
    }
    assert!(pole_verdicts(&line.results).is_empty());
    assert_eq!(maths.health().windows_not_fitted, 0);
}

#[test]
fn damping_falling_to_zero_flags_near_then_outside_then_back_inside() {
    let (mut maths, mut line, mut o) = (maths(), Line::new(), Oscillator::new());
    maths.declare_poles("line-1", "PT-7");
    let t = oscillate(&mut maths, &mut line, &mut o, 0, 2, 0.9, 0.3);
    assert!(pole_verdicts(&line.results).is_empty());
    let t = oscillate(&mut maths, &mut line, &mut o, t, 2, 0.995, 0.3);
    let near = pole_verdicts(&line.results);
    assert!(!near.is_empty(), "{:?}", maths.health());
    assert!(
        near.iter().all(|v| v.state == poles::PoleState::Near),
        "{near:?}"
    );
    let t = oscillate(&mut maths, &mut line, &mut o, t, 1, 1.006, 0.3);
    let last = *pole_verdicts(&line.results).last().unwrap();
    assert_eq!(last.state, poles::PoleState::Outside, "{last:?}");
    assert!(last.damping < 0.0 && last.radius >= 1.0);
    assert_eq!(last.readings as usize, maths.settings.poles.window);
    assert_eq!(last.to_seq - last.from_seq + 1, u64::from(last.readings));
    let before = line.results.len();
    oscillate(&mut maths, &mut line, &mut o, t, 3, 0.5, 0.3);
    let back: Vec<_> = pole_verdicts(&line.results[before..])
        .into_iter()
        .cloned()
        .collect();
    // Once back inside: the first full window after the decay says so, then nothing.
    assert!(back.len() <= 2, "{back:?}");
    assert_eq!(
        back.last().unwrap().state,
        poles::PoleState::Inside,
        "{back:?}"
    );
}

#[test]
fn uneven_flat_and_undeclared_windows_are_not_fitted() {
    let (mut maths, mut line) = (maths(), Line::new());
    maths.declare_poles("line-1", "LT-1");
    let window = maths.settings.poles.window;
    for i in 0..window {
        line.read(&mut maths, "LT-1", 100 * i as i64, 3.0, false);
    }
    assert_eq!(
        maths.pole_look("line-1", "LT-1").unwrap().last,
        Some(Err(poles::NotFitted::Flat))
    );
    let mut noise = Noise::new();
    let mut t = 100 * window as i64;
    for i in 0..window {
        t += if i % 2 == 0 { 100 } else { 500 };
        line.read(&mut maths, "LT-1", t, noise.next(), false);
    }
    assert_eq!(
        maths.pole_look("line-1", "LT-1").unwrap().last,
        Some(Err(poles::NotFitted::Uneven))
    );
    assert_eq!(maths.health().windows_not_fitted, 2);
    assert!(maths.pole_look("line-1", "XX-0").is_none());
    let budget = maths.budget();
    assert!(budget.pole_tag_bytes >= window * 8 && budget.pole_tags > 0);
}

#[test]
fn a_step_inside_a_window_is_not_fitted() {
    let (mut maths, mut line, mut noise) = (maths(), Line::new(), Noise::new());
    maths.declare_poles("line-1", "FT-3");
    let window = maths.settings.poles.window;
    for i in 0..window {
        let level = if i < window / 2 { 10.0 } else { 14.0 };
        line.read(
            &mut maths,
            "FT-3",
            100 * i as i64,
            level + noise.next(),
            false,
        );
    }
    assert_eq!(
        maths.pole_look("line-1", "FT-3").unwrap().last,
        Some(Err(poles::NotFitted::Changed))
    );
    assert!(pole_verdicts(&line.results).is_empty());
}

const TANK: &str = r#"
[[balance]]
name = "tank 1 water"
unit = "m3/s"
window_ms = 60000
tolerance = 0.0005
relative = 0.02

[[balance.term]]
role = "in"
device = "line-1"
address = "FT-101"
unit = "m3/h"
scale = 0.000277777778

[[balance.term]]
role = "out"
device = "line-1"
address = "FT-102"
unit = "m3/h"
scale = 0.000277777778

[[balance.term]]
role = "store"
device = "line-1"
address = "LT-100"
unit = "m"
scale = 12.5
"#;

fn balance_verdicts(results: &[MathsRecord]) -> Vec<&BalanceVerdict> {
    results
        .iter()
        .filter_map(|r| match r {
            MathsRecord::BalanceVerdict(v) => Some(v),
            _ => None,
        })
        .collect()
}

/// A tank: `inflow` and `outflow` in m3/h, a level in m over 12.5 m2, one reading of each a
/// second from `from_s` for `seconds`; the level follows what really flows (`leak` m3/h lost).
fn tank(
    maths: &mut Maths,
    line: &mut Line,
    level: &mut f64,
    from_s: i64,
    seconds: i64,
    (inflow, outflow, leak): (f64, f64, f64),
    skip_out: bool,
) {
    for s in from_s..from_s + seconds {
        let at = s * 1000;
        line.read(maths, "FT-101", at, inflow, false);
        if !skip_out {
            line.read(maths, "FT-102", at, outflow, false);
        }
        line.read(maths, "LT-100", at, *level, false);
        *level += (inflow - outflow - leak) / 3600.0 / 12.5;
    }
}

#[test]
fn a_tank_that_balances_raises_nothing_and_a_leak_is_off_with_its_residual() {
    let (mut maths, mut line) = (maths(), Line::new());
    assert_eq!(maths.declare_balances(TANK).unwrap(), 1);
    let mut level = 2.0;
    tank(
        &mut maths,
        &mut line,
        &mut level,
        0,
        300,
        (36.0, 30.0, 0.0),
        false,
    );
    assert!(balance_verdicts(&line.results).is_empty());
    let look = maths.balance_look("tank 1 water").unwrap();
    let last = look.last.unwrap();
    assert_eq!(last.state, balance::BalanceState::Holds);
    assert!(last.residual.abs() < 1e-6, "{last:?}");
    // A leak of 3.6 m3/h (0.001 m3/s): more than 0.0005 and more than 2 % of 0.01 m3/s.
    tank(
        &mut maths,
        &mut line,
        &mut level,
        300,
        300,
        (36.0, 30.0, 3.6),
        false,
    );
    let off = balance_verdicts(&line.results);
    assert!(!off.is_empty());
    for v in &off {
        assert_eq!(v.state, balance::BalanceState::Off, "{v:?}");
        assert!((v.residual - 0.001).abs() < 2e-5, "{v:?}");
        assert_eq!(v.to_ms - v.from_ms, 60_000);
        assert_eq!(v.tags, ["line-1/FT-101", "line-1/FT-102", "line-1/LT-100"]);
        assert!(v.from_seq <= v.to_seq);
    }
    // Fixed: one verdict says it holds again, then nothing.
    let before = line.results.len();
    tank(
        &mut maths,
        &mut line,
        &mut level,
        600,
        300,
        (36.0, 30.0, 0.0),
        false,
    );
    // (The leak's last window closes only after its settle time, in this phase.)
    let back = balance_verdicts(&line.results[before..]);
    let holds: Vec<_> = back
        .iter()
        .filter(|v| v.state == balance::BalanceState::Holds)
        .collect();
    assert_eq!(holds.len(), 1, "{back:?}");
    assert!(holds[0].from_ms >= 600_000);
    assert_eq!(back.last().unwrap().state, balance::BalanceState::Holds);
}

#[test]
fn a_missing_flow_is_a_gap_naming_it_and_a_late_reading_is_counted() {
    let (mut maths, mut line) = (maths(), Line::new());
    maths.declare_balances(TANK).unwrap();
    let mut level = 2.0;
    tank(
        &mut maths,
        &mut line,
        &mut level,
        0,
        200,
        (36.0, 30.0, 0.0),
        true,
    );
    let gaps = balance_verdicts(&line.results);
    assert!(!gaps.is_empty());
    for v in &gaps {
        assert_eq!(v.state, balance::BalanceState::Gap);
        assert!(v.reason.contains("line-1/FT-102"), "{}", v.reason);
        assert_eq!((v.residual, v.inflow), (0.0, 0.0));
    }
    // A reading for the first window, long closed: counted, never changes a sealed verdict.
    let sealed = line.results.len();
    line.read(&mut maths, "FT-102", 5_000, 30.0, false);
    assert_eq!(maths.health().late_readings, 1);
    assert_eq!(line.results.len(), sealed);
}

#[test]
fn a_tag_mapped_in_another_unit_is_a_gap_never_converted() {
    let (mut maths, mut line) = (maths(), Line::new());
    maths.declare_balances(TANK).unwrap();
    maths.declare_unit("line-1", "FT-102", "l/s");
    let mut level = 2.0;
    tank(
        &mut maths,
        &mut line,
        &mut level,
        0,
        200,
        (36.0, 30.0, 0.0),
        false,
    );
    let v = balance_verdicts(&line.results)[0];
    assert_eq!(v.state, balance::BalanceState::Gap);
    assert!(
        v.reason.contains("l/s") && v.reason.contains("m3/h"),
        "{}",
        v.reason
    );
}

#[test]
fn a_refused_balances_file_keeps_what_was_followed() {
    let mut maths = maths();
    maths.declare_balances(TANK).unwrap();
    assert!(maths.declare_balances("[[balance]]\nname = 3").is_err());
    assert!(maths.balance_look("tank 1 water").is_some());
    let shipped = std::fs::read_to_string(repo("config/maths-balances.toml")).unwrap();
    assert_eq!(maths.declare_balances(&shipped).unwrap(), 0);
    let example: String = shipped
        .lines()
        .filter_map(|l| l.strip_prefix("# "))
        .skip_while(|l| !l.starts_with("[[balance]]"))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(maths.declare_balances(&example).unwrap(), 1);
}

#[test]
fn a_full_window_budget_admits_the_reading_that_closes_the_old_window() {
    let (mut maths, mut line) = (maths(), Line::new());
    maths.settings.balances.max_open_windows = 1;
    maths.settings.balances.settle_ms = 0;
    maths.declare_balances(TANK).unwrap();
    line.read(&mut maths, "FT-101", 0, 36.0, false);
    let first = line.read(&mut maths, "FT-101", 60_000, 36.0, false);
    line.read(&mut maths, "FT-101", 120_000, 36.0, false);
    let look = maths.balance_look("tank 1 water").unwrap();
    assert_eq!(look.open, 1);
    let closed = look.last.unwrap();
    assert_eq!((closed.from_seq, closed.to_seq), (first, first));
    assert_eq!(closed.from_ms, 60_000);
    assert_eq!(maths.health().late_readings, 0);
}

#[test]
fn unrelated_traffic_leaves_each_declared_pole_and_balance_window_untouched() {
    let (mut maths, mut line) = (maths(), Line::new());
    let count = maths
        .settings
        .balances
        .max_balances
        .min(maths.settings.poles.max_tags);
    let tags: Vec<_> = (0..count).map(|i| format!("flow-{i}")).collect();
    let mut document = String::new();
    for tag in &tags {
        assert!(maths.declare_poles("line-1", tag));
        document.push_str(&TANK.replace("tank 1 water", tag).replace("FT-101", tag));
    }
    assert_eq!(maths.declare_balances(&document).unwrap(), count);
    for tag in &tags {
        line.read(&mut maths, tag, 0, 1.0, false);
    }
    for i in 0..10_000 {
        line.read(&mut maths, "unrelated", 120_000 + i, 1.0, false);
    }
    for tag in &tags {
        assert_eq!(maths.pole_look("line-1", tag).unwrap().filled, 1);
        let look = maths.balance_look(tag).unwrap();
        assert_eq!(look.open, 1);
        assert!(look.last.is_none());
    }
}

#[test]
fn oversized_fit_parameters_are_refused_before_any_allocation() {
    let settings = maths().settings;
    let mut poles = settings.poles.clone();
    poles.order = usize::MAX;
    assert!(poles.check().is_err());
    let mut poles = settings.poles;
    poles.window = usize::MAX;
    assert!(poles.check().is_err());
    let mut balances = settings.balances;
    balances.max_terms = usize::MAX;
    assert!(balances.check().is_err());
}

#[test]
fn a_timestamp_at_the_end_of_the_clock_cannot_prematurely_seal_a_window() {
    let mut maths = maths();
    maths.declare_balances(TANK).unwrap();
    let key = ("line-1".to_owned(), "FT-101".to_owned());
    maths.balances(&key, Some(1.0), 1, i64::MAX);
    maths.balances(&key, Some(2.0), 2, i64::MAX);
    let look = maths.balance_look("tank 1 water").unwrap();
    assert_eq!(look.open, 1);
    assert!(look.last.is_none());
    assert_eq!(maths.health().late_readings, 0);
}
