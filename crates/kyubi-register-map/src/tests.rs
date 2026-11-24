#![allow(clippy::unwrap_used)]
use super::physics::{Checks, Samples, Verdict, verify};
use super::shape::{fingerprint, propose};
use super::*;

fn pack(name: &str) -> Pack {
    let text = shipped().into_iter().find(|(n, _)| *n == name).unwrap().1;
    Pack::parse(text).unwrap()
}

#[test]
fn shipped_packs_parse_and_give_their_points_for_a_unit() {
    let meter = pack("example-energy-meter.toml");
    assert_eq!(meter.point.len(), 10);
    assert_eq!(meter.points(3)[0], "3/input/0/float32/CDAB");
    let vfd = pack("example-vfd.toml");
    let state = vfd.point_at("1/holding/0/uint16").unwrap();
    assert_eq!(state.meaning(2.0), Some("fault"));
    assert_eq!(state.meaning(1.5), None);
    let current = vfd.point_at("7/holding/2/uint16").unwrap();
    assert!((current.engineering(123.0) - 12.3).abs() < 1e-9);
}

#[test]
fn hostile_packs_are_refused_with_their_reason() {
    let good = include_str!("../../../context/register-maps/example-vfd.toml");
    for (bad, why) in [
        (
            good.replace("holding/0/uint16", "holding/65535/float32"),
            "register address",
        ),
        (
            good.replace("holding/1/uint16", "coil/1/uint16"),
            "register address",
        ),
        (
            good.replace("holding/1/uint16", "holding/1/uint16;rm"),
            "register address",
        ),
        (good.replace("scale = 0.1", "scale = 0.0"), "scale"),
        (good.replace("Motor speed", "Drive state"), "own name"),
        (
            good.replace("[[point]]", "[[point]]\nwrite = true"),
            "unknown",
        ),
        (format!("{good}\n[pack.extra]\nx = 1\n"), ""),
    ] {
        let e = Pack::parse(&bad).unwrap_err();
        assert!(e.0.contains(why), "{why}: {e}");
    }
}

#[test]
fn identity_selects_the_pack_and_ambiguity_leaves_it_to_a_person() {
    let packs = vec![pack("example-energy-meter.toml"), pack("example-vfd.toml")];
    let said = Said {
        vendor: Some(" example ".into()),
        product_code: Some("EXAMPLE-VFD".into()),
        registers: vec![],
    };
    assert_eq!(choose(&packs, &said).unwrap().pack.model, "EXAMPLE-VFD");
    // No device identification: the model register.
    let said = Said {
        registers: vec![("holding/28/uint16".into(), 4242.0)],
        ..Said::default()
    };
    assert_eq!(choose(&packs, &said).unwrap().pack.model, "EXAMPLE-EM3");
    assert!(choose(&packs, &Said::default()).is_none());
    let twice = vec![pack("example-vfd.toml"), pack("example-vfd.toml")];
    let said = Said {
        vendor: Some("EXAMPLE".into()),
        product_code: Some("EXAMPLE-VFD".into()),
        registers: vec![],
    };
    assert!(
        choose(&twice, &said).is_none(),
        "two packs match: a person chooses"
    );
}

#[test]
fn a_confirmed_map_exports_as_a_pack_that_reads_back_the_same() {
    for (name, _) in shipped() {
        let p = pack(name);
        let text = p.to_toml().unwrap();
        assert_eq!(Pack::parse(&text).unwrap(), p, "{name}");
        // A map, never values: nothing in it but the map's own fields.
        assert!(!text.contains("value =") || text.contains("model_register"));
    }
}

/// A simulated meter: 230 V per phase with a little imbalance, 10 A, PF 0.9, at 50 Hz,
/// energy integrating its power, one sample a minute for an hour.
fn meter_samples(swap_current_and_voltage: bool) -> Samples {
    let mut energy_kwh = 1000.0;
    let mut out = Vec::new();
    for minute in 0..60i64 {
        let volts = [230.0, 231.0, 229.5];
        let amps = [10.0 + (minute % 5) as f64 * 0.1, 10.2, 9.9];
        let pf = 0.9;
        let power: f64 = volts.iter().zip(&amps).map(|(v, a)| v * a * pf).sum();
        let mut s = BTreeMap::new();
        for (i, phase) in ["L1", "L2", "L3"].iter().enumerate() {
            let (v, a) = if swap_current_and_voltage {
                (amps[i], volts[i])
            } else {
                (volts[i], amps[i])
            };
            s.insert(format!("Voltage {phase}-N"), v);
            s.insert(format!("Current {phase}"), a);
        }
        s.insert("Total active power".into(), power);
        s.insert("Power factor".into(), pf);
        s.insert("Frequency".into(), 50.02);
        s.insert("Active energy import".into(), energy_kwh);
        out.push((minute * 60_000, s));
        energy_kwh += power / 1000.0 / 60.0;
    }
    out
}

#[test]
fn the_physics_proves_a_right_meter_map_and_finds_a_wrong_one() {
    let meter = pack("example-energy-meter.toml");
    let checks = Checks::shipped().unwrap();
    let right = verify(&meter, &checks, &meter_samples(false));
    let ids: Vec<&str> = right.iter().map(|e| e.check.as_str()).collect();
    assert_eq!(
        ids,
        [
            "power-is-volts-times-amps",
            "energy-integrates-power",
            "frequency-near-nominal",
            "phase-voltages-balanced"
        ]
    );
    assert!(
        right.iter().all(|e| e.verdict == Verdict::For),
        "{right:#?}"
    );
    // Voltage and current claimed the wrong way round: the phases are not balanced as voltages
    // should be... but the product still holds; the frequency check still passes.
    let swapped = verify(&meter, &checks, &meter_samples(true));
    let balanced = swapped
        .iter()
        .find(|e| e.check == "phase-voltages-balanced")
        .unwrap();
    assert_eq!(balanced.verdict, Verdict::For, "currents are balanced too");
    // A power register that is really something else (scaled by 1000): the product fails.
    let mut wrong = meter.clone();
    wrong
        .point
        .iter_mut()
        .find(|p| p.name == "Total active power")
        .unwrap()
        .scale = 1000.0;
    let found = verify(&wrong, &checks, &meter_samples(false));
    let product = found
        .iter()
        .find(|e| e.check == "power-is-volts-times-amps")
        .unwrap();
    assert_eq!(product.verdict, Verdict::Against, "{}", product.words);
    let energy = found
        .iter()
        .find(|e| e.check == "energy-integrates-power")
        .unwrap();
    assert_eq!(energy.verdict, Verdict::Against, "{}", energy.words);
    // A frequency register at 60x: against.
    let mut hz = meter.clone();
    hz.point
        .iter_mut()
        .find(|p| p.name == "Frequency")
        .unwrap()
        .scale = 60.0;
    let f = verify(&hz, &checks, &meter_samples(false));
    assert_eq!(
        f.iter()
            .find(|e| e.check == "frequency-near-nominal")
            .unwrap()
            .verdict,
        Verdict::Against
    );
}

#[test]
fn a_drive_draws_more_current_running_than_stopped() {
    let vfd = pack("example-vfd.toml");
    let checks = Checks::shipped().unwrap();
    let samples: Samples = (0..20)
        .map(|i| {
            let running = i >= 10;
            let mut s = BTreeMap::new();
            s.insert("Drive state".into(), if running { 1.0 } else { 0.0 });
            s.insert("Motor current".into(), if running { 152.0 } else { 3.0 });
            s.insert(
                "Output frequency".into(),
                if running { 5000.0 } else { 0.0 },
            );
            (i * 1000, s)
        })
        .collect();
    let e = verify(&vfd, &checks, &samples);
    let rises = e
        .iter()
        .find(|e| e.check == "current-rises-when-running")
        .unwrap();
    assert_eq!(rises.verdict, Verdict::For, "{}", rises.words);
    let backwards: Samples = samples
        .iter()
        .map(|(t, s)| {
            let mut s = s.clone();
            let state = s["Drive state"];
            s.insert("Drive state".into(), 1.0 - state);
            (*t, s)
        })
        .collect();
    let e = verify(&vfd, &checks, &backwards);
    assert_eq!(
        e.iter()
            .find(|e| e.check == "current-rises-when-running")
            .unwrap()
            .verdict,
        Verdict::Against,
        "meanings the wrong way round"
    );
}

#[test]
fn hostile_checks_are_refused() {
    let text = include_str!("../../../context/register-maps/physics.toml");
    assert!(
        Checks::parse(&text.replace("holds = \"running > stopped\"", "holds = \"((running\""))
            .is_err()
    );
    assert!(Checks::parse(&text.replace("over = \"all\"", "over = \"sometimes\"")).is_err());
    assert!(Checks::parse(&format!("{text}\n[extra]\n")).is_err());
    let long = format!("holds = \"{}\"", "1 + ".repeat(2000) + "1");
    assert!(
        Checks::parse(&text.replace("holds = \"running > stopped\"", &long)).is_err(),
        "bounded formulas"
    );
}

fn words_of(v: f32, cdab: bool) -> [u16; 2] {
    let b = v.to_be_bytes();
    let (hi, lo) = (
        u16::from_be_bytes([b[0], b[1]]),
        u16::from_be_bytes([b[2], b[3]]),
    );
    if cdab { [lo, hi] } else { [hi, lo] }
}

#[test]
fn shapes_and_proposals_from_a_probe_of_a_meter() {
    // Registers 0-1: a voltage float CDAB; 2: a state; 3: constant; 4-5: an energy counter
    // ABCD; 6: unreadable in one round.
    let rounds: Vec<Option<Vec<u16>>> = (0..4u16)
        .map(|r| {
            let v = words_of(230.0 + f32::from(r) * 0.3, true);
            let counter = 70_000u32 + u32::from(r) * 5;
            let c = counter.to_be_bytes();
            Some(vec![
                v[0],
                v[1],
                r % 2,
                7,
                u16::from_be_bytes([c[0], c[1]]),
                u16::from_be_bytes([c[2], c[3]]),
            ])
        })
        .collect();
    let shapes = fingerprint(100, &rounds);
    assert!(shapes.iter().all(|s| s.present));
    assert_eq!(shapes[2].states, Some(vec![0, 1]));
    assert!(!shapes[3].changing);
    assert!(shapes[5].monotonic);
    let proposals = propose(100, &rounds);
    let first = &proposals[0];
    assert_eq!(
        (first.register, first.kind, first.order),
        (100, "float32", Some("CDAB"))
    );
    assert!((first.values[0] - 230.0).abs() < 1e-3);
    assert!(
        proposals
            .iter()
            .any(|p| p.register == 102 && p.kind == "uint16" && p.reason.contains("state"))
    );
    assert!(
        proposals
            .iter()
            .any(|p| p.register == 104 && p.kind == "uint32" && p.order == Some("ABCD"))
    );
    assert!(
        !proposals.iter().any(|p| p.register == 103),
        "a constant proposes nothing"
    );
    // A failed round makes nothing present.
    let mut partial = rounds.clone();
    partial[1] = None;
    assert!(fingerprint(100, &partial).iter().all(|s| !s.present));
}

#[test]
fn observed_values_that_contradict_a_claimed_type_scale_or_unit_are_flagged() {
    let meter = pack("example-energy-meter.toml");
    let checks = Checks::shipped().unwrap();
    assert!(super::physics::cross_check(&meter, &checks, &meter_samples(false)).is_empty());
    // A voltage read with the wrong word order: huge or not a number.
    let mut samples = meter_samples(false);
    for (_, s) in &mut samples {
        s.insert("Voltage L1-N".into(), 1.7e38);
        s.insert("Frequency".into(), f64::NAN);
    }
    let found = super::physics::cross_check(&meter, &checks, &samples);
    assert!(
        found
            .iter()
            .any(|e| e.points == ["Voltage L1-N"] && e.words.contains("outside")),
        "{found:#?}"
    );
    assert!(
        found
            .iter()
            .any(|e| e.points == ["Frequency"] && e.words.contains("not numbers"))
    );
    // A drive state taking a value its meanings do not name.
    let vfd = pack("example-vfd.toml");
    let s: Samples = vec![(0, BTreeMap::from([("Drive state".to_owned(), 7.0)]))];
    let found = super::physics::cross_check(&vfd, &checks, &s);
    assert!(found[0].words.contains("do not name"), "{found:#?}");
}
