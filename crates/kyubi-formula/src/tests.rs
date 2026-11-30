#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]
use super::*;
use kyubi_adapter_contract::submission::{
    IdentityPart, Operation, PayloadKind, Revision, content_digest,
};
use kyubi_business::business::{BusinessObservation, ObservationIdentity};
use kyubi_core::{
    Chain, ChannelAddress, DataGap, DeviceId, EdgeId, GapCause, Hash32, LogId, MonoNs,
    PayloadEncoding, RawReading, Record, RunId, SourceChannel, TimestampMs,
};
use kyubi_fs::calendar::{HOUR_MS, MINUTE_MS};
use kyubi_profiler::read::Feed;
use kyubi_rules_lang::pack::Pack as Units;
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

/// Midnight UTC of one day; the shift runs 06:00 to 14:00.
const DAY: i64 = 19_700 * 24 * HOUR_MS;
const SHIFT: i64 = DAY + 6 * HOUR_MS;

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn settings() -> Settings {
    toml::from_str(&std::fs::read_to_string(repo("config/formula.toml")).unwrap()).unwrap()
}

fn units() -> Units {
    let bytes = std::fs::read(repo("rules-packs/default/pack.json")).unwrap();
    Units::parse(&bytes, bytes.len()).unwrap()
}

fn shipped() -> Catalogue {
    Catalogue::load_dir(&repo("config/formulas"), &units(), &settings()).unwrap()
}

fn log() -> LogId {
    LogId::raw(EdgeId::new("edge-a").unwrap())
}

fn channel(device: &str, tag: &str) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new(device).unwrap(),
        adapter: "simulator".into(),
        address: ChannelAddress::new(tag).unwrap(),
        encoding: PayloadEncoding::F64Be,
    }
}

struct Plant {
    chain: Chain,
    engine: Formulas,
    results: Vec<FormulaResult>,
}

impl Plant {
    fn new(settings: Settings) -> Self {
        Self {
            chain: Chain::new(log()),
            engine: Formulas::new(Arc::new(shipped()), settings, log()),
            results: Vec::new(),
        }
    }

    fn machine(&mut self, name: &str) {
        let inputs = [
            ("state", Source::Channel(channel(name, "state").id())),
            ("total", Source::Channel(channel(name, "total").id())),
            ("good", Source::Channel(channel(name, "good").id())),
            ("energy", Source::Channel(channel(name, "energy").id())),
            ("ideal_cycle", Source::Fixed(20.0)),
        ];
        self.engine
            .bind(Instance {
                name: name.into(),
                inputs: inputs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
                members: Vec::new(),
            })
            .unwrap();
    }

    fn seal(&mut self, record: Record) -> u64 {
        let envelope = self.chain.append(record).unwrap();
        self.engine.feed(&envelope);
        self.results.extend(self.engine.take().into_iter().map(|r| {
            let FormulaRecord::Result(r) = r;
            r
        }));
        envelope.id().get()
    }

    /// A reading taken at `origin`, received at `wall`.
    fn late(&mut self, device: &str, tag: &str, origin: i64, wall: i64, value: f64) -> u64 {
        self.seal(Record::RawPayload(RawReading {
            channel: channel(device, tag),
            payload: value.to_be_bytes().to_vec().into(),
            run: RunId::new(1),
            t_wall: TimestampMs::new(wall),
            t_origin: Some(TimestampMs::new(origin)),
            t_mono: MonoNs::new(0),
            source_id: None,
            source_quality: None,
            late: None,
        }))
    }

    fn read(&mut self, device: &str, tag: &str, at: i64, value: f64) -> u64 {
        self.late(device, tag, at, at, value)
    }

    /// One shift: running from 06:00, a fault 10:00-10:30, a planned stop 12:00-13:00; `made`
    /// parts of which `good` good; energy from 500 kWh up by `kwh`.
    fn shift(&mut self, name: &str, made: f64, good: f64, kwh: f64) {
        let s = SHIFT;
        self.read(name, "state", s, 1.0);
        self.read(name, "total", s, 1000.0);
        self.read(name, "good", s, 900.0);
        self.read(name, "energy", s, 500.0);
        self.read(name, "state", s + 4 * HOUR_MS, 4.0);
        self.read(name, "state", s + 4 * HOUR_MS + 30 * MINUTE_MS, 1.0);
        self.read(name, "state", s + 6 * HOUR_MS, 3.0);
        self.read(name, "state", s + 7 * HOUR_MS, 1.0);
        self.read(name, "total", s + 8 * HOUR_MS - MINUTE_MS, 1000.0 + made);
        self.read(name, "good", s + 8 * HOUR_MS - MINUTE_MS, 900.0 + good);
        self.read(name, "energy", s + 8 * HOUR_MS - MINUTE_MS, 500.0 + kwh);
    }

    /// Event time moves past the shift's end and its settle time.
    fn next_shift(&mut self, name: &str) {
        self.read(name, "state", SHIFT + 8 * HOUR_MS + 5 * MINUTE_MS, 1.0);
    }

    fn value(&self, formula: &str, instance: &str) -> f64 {
        match &self.result(formula, instance).outcome {
            Outcome::Value { value, .. } => *value,
            Outcome::Gap(why) => panic!("{formula} of {instance} is a gap: {why}"),
        }
    }

    fn result(&self, formula: &str, instance: &str) -> &FormulaResult {
        self.results
            .iter()
            .rev()
            .find(|r| r.formula == formula && r.instance == instance)
            .unwrap_or_else(|| panic!("no {formula} for {instance}: {:?}", self.results))
    }

    fn gap(&self, formula: &str, instance: &str) -> String {
        match &self.result(formula, instance).outcome {
            Outcome::Gap(why) => why.clone(),
            other => panic!("{formula} of {instance} is {other:?}"),
        }
    }
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

#[test]
fn shipped_packs_load_in_dependency_order() {
    let catalogue = shipped();
    let order = catalogue
        .formulas()
        .iter()
        .map(|f| f.id.as_str())
        .collect::<Vec<_>>();
    let at = |id: &str| order.iter().position(|o| *o == id).unwrap();
    assert!(at("oee_availability") < at("oee") && at("oee_performance") < at("oee"));
    assert!(at("oee_quality") < at("oee") && at("oee") < at("line_oee"));
    assert_eq!(order.len(), 15);
    let oee = catalogue.formula("oee").unwrap();
    assert_eq!(oee.window_start(SHIFT + 3 * HOUR_MS), SHIFT);
    assert_eq!(oee.window_start(SHIFT - 1), SHIFT - 8 * HOUR_MS);
    assert!(catalogue.formula("line_oee").unwrap().over_members);
    // An empty pack set works.
    let empty = Catalogue::load(&[], &units(), &settings()).unwrap();
    assert!(empty.formulas().is_empty());
}

fn refusal(pack: &str) -> String {
    let machine = std::fs::read_to_string(repo("config/formulas/machine.toml")).unwrap();
    Catalogue::load(
        &[
            ("machine.toml".into(), machine),
            ("bad.toml".into(), pack.into()),
        ],
        &units(),
        &settings(),
    )
    .unwrap_err()
    .to_string()
}

fn one(id: &str, unit: &str, window: &str, expression: &str) -> String {
    format!(
        "edition = \"t\"\n[[formula]]\nid = \"{id}\"\ntitle = \"t\"\nunit = \"{unit}\"\nwindow = \"{window}\"\nexpression = \"{expression}\"\n"
    )
}

#[test]
fn hostile_or_wrong_packs_are_refused_with_the_reason() {
    let cases = [
        (one("a", "1", "8h", "nobody / 2"), "unknown name nobody"),
        (one("a", "1", "8h", "delta(energy, window) + window_length"), "bad.toml: a:"),
        (one("a", "%", "8h", "time_in(state, 'running', window) > window_length"), "a yes/no formula has the unit 1"),
        (one("a", "1", "8h", "a * 2"), "a formula cannot read itself"),
        (one("a", "kWh", "8h", "time_in(state, 'running', window)"), "does not convert to kWh"),
        (one("a", "1", "8h", "system('rm -rf /')"), "invalid expression function"),
        (one("a", "1", "8h", &format!("{}1{}", "(".repeat(40), ")".repeat(40))), "nesting budget"),
        (one("a", "1", "8h", &"1 + ".repeat(600)), "byte budget"),
        (one("window", "1", "8h", "1"), "word of the expression language"),
        (one("Bad-Name", "1", "8h", "1"), "a name is a lower-case letter"),
        (one("a", "1", "0s", "1"), "longer than nothing"),
        (one("state", "1", "8h", "1"), "both an input and a formula"),
        (
            format!("{}{}", one("a", "1", "8h", "b"), one("b", "1", "8h", "a").replace("edition = \"t\"\n", "")),
            "in a circle",
        ),
        (
            format!("{}{}", one("a", "1", "8h", "1"), one("b", "1", "1d", "a").replace("edition = \"t\"\n", "")),
            "another window",
        ),
        (
            format!("{}{}", one("a", "1", "8h", "1"), one("a", "1", "8h", "1").replace("edition = \"t\"\n", "")),
            "defined twice",
        ),
        ("edition = \"t\"\n[inputs.state]\nunit = \"s\"\n".into(), "defined differently"),
        ("edition = \"t\"\nsurprise = 1\n".into(), "unknown field"),
        ("edition = \"t\"\n[units.h]\ndimension = \"time\"\nfactor = 1.0\noffset = 0.0\naliases = []\n".into(), "already in the catalogue"),
        ("x".repeat(70_000), "larger than"),
        (
            "edition = \"t\"\n[inputs.plain]\n".to_owned() + &one("a", "1", "8h", "delta(plain, window)").replace("edition = \"t\"\n", ""),
            "give plain its counter",
        ),
    ];
    for (pack, expected) in cases {
        let why = refusal(&pack);
        assert!(why.contains(expected), "{expected:?} not in {why:?}");
    }
}

#[test]
fn oee_per_machine_and_line_from_readings() {
    let mut plant = Plant::new(settings());
    for m in ["m1", "m2"] {
        plant.machine(m);
    }
    plant
        .engine
        .bind(Instance {
            name: "line-1".into(),
            inputs: BTreeMap::new(),
            members: vec!["m1".into(), "m2".into()],
        })
        .unwrap();
    plant.shift("m1", 1000.0, 950.0, 250.0);
    plant.shift("m2", 1170.0, 1170.0, 300.0);
    assert!(
        plant.results.is_empty(),
        "nothing is sealed before the shift ends"
    );
    plant.next_shift("m1");
    // Running 4 h + 1.5 h + 1 h = 6.5 h of a planned 7 h (8 h less the planned stop).
    let availability = 6.5 / 7.0;
    close(plant.value("oee_availability", "m1"), availability);
    close(
        plant.value("oee_performance", "m1"),
        20.0 * 1000.0 / (6.5 * 3600.0),
    );
    close(plant.value("oee_quality", "m1"), 0.95);
    let m1 = availability * (20.0 * 1000.0 / 23400.0) * 0.95 * 100.0;
    close(plant.value("oee", "m1"), m1);
    let m2 = availability * (20.0 * 1170.0 / 23400.0) * 100.0;
    close(plant.value("oee", "m2"), m2);
    close(plant.value("line_oee", "line-1"), f64::midpoint(m1, m2));
    close(plant.value("energy_per_unit", "m1"), 0.25);
    let oee = plant.result("oee", "m1");
    assert_eq!(
        (oee.from_ms, oee.to_ms, oee.revision),
        (SHIFT, SHIFT + 8 * HOUR_MS, 0)
    );
    assert_eq!(
        oee.digest,
        plant
            .engine
            .look("oee", "m1")
            .unwrap()
            .sealed
            .unwrap()
            .digest
    );
    assert!(matches!(&oee.outcome, Outcome::Value { unit, uncertain: false, .. } if unit == "%"));
    // The line has no inputs of its own: no availability, no gap for it.
    assert!(
        !plant
            .results
            .iter()
            .any(|r| r.instance == "line-1" && r.formula != "line_oee")
    );
    // Each window once: no figure is sealed twice.
    let mut seen = std::collections::BTreeSet::new();
    assert!(plant.results.iter().all(|r| seen.insert((
        r.formula.clone(),
        r.instance.clone(),
        r.from_ms,
        r.revision
    ))));
}

#[test]
fn a_figure_that_cannot_be_computed_is_a_gap_with_its_reason() {
    let mut plant = Plant::new(settings());
    for m in ["idle", "gapped", "odd"] {
        plant.machine(m);
    }
    // Idle all shift: performance divides by zero running time.
    plant.read("idle", "state", SHIFT, 2.0);
    plant.read("idle", "total", SHIFT, 10.0);
    plant.read("idle", "total", SHIFT + HOUR_MS, 10.0);
    // A sealed gap in the state channel.
    plant.shift("gapped", 100.0, 90.0, 1.0);
    plant.seal(Record::DataGap(DataGap {
        channel: channel("gapped", "state").id(),
        cause: GapCause::Disconnected,
        last_seen: TimestampMs::new(SHIFT + 7 * HOUR_MS),
        detected_at: TimestampMs::new(SHIFT + 7 * HOUR_MS + MINUTE_MS),
        lost: None,
    }));
    plant.read("gapped", "state", SHIFT + 7 * HOUR_MS + 20 * MINUTE_MS, 1.0);
    // A state value outside the state list.
    let odd = plant.read("odd", "state", SHIFT, 9.0);
    plant.next_shift("idle");
    assert_eq!(
        plant.gap("oee_performance", "idle"),
        "division by zero: time_in(state, 'running', window) is 0"
    );
    assert_eq!(plant.value("oee_availability", "idle"), 0.0);
    assert!(
        plant
            .gap("oee", "idle")
            .starts_with("oee_performance of idle: division by zero")
    );
    assert_eq!(
        plant.gap("oee_availability", "gapped"),
        "state has a sealed gap in the window"
    );
    assert_eq!(
        plant.gap("oee_availability", "odd"),
        format!("state reads 9, which is not one of its states (record {odd})")
    );
    // Nothing it reads arrived: quality is not computed for it at all (only what changes).
    assert!(
        !plant
            .results
            .iter()
            .any(|r| r.instance == "odd" && r.formula == "oee_quality")
    );
    assert_eq!(plant.gap("oee_quality", "idle"), "no reading of good");
}

#[test]
fn late_data_reopens_only_what_it_touches_and_seals_a_revision() {
    let mut plant = Plant::new(settings());
    plant.machine("m1");
    plant.shift("m1", 1000.0, 950.0, 250.0);
    plant.next_shift("m1");
    let before = plant.results.len();
    let quality = plant.value("oee_quality", "m1");
    close(quality, 0.95);
    // A good-count reading from 13:59:30 arrives after the shift was sealed (origin trusted).
    let wall = SHIFT + 8 * HOUR_MS + 4 * MINUTE_MS;
    plant.late(
        "m1",
        "good",
        SHIFT + 8 * HOUR_MS - 30_000,
        wall,
        900.0 + 960.0,
    );
    let new = &plant.results[before..];
    let names = new.iter().map(|r| r.formula.as_str()).collect::<Vec<_>>();
    assert_eq!(
        names,
        ["oee_quality", "oee"],
        "only quality and what reads it"
    );
    assert!(new.iter().all(|r| r.revision == 1 && r.from_ms == SHIFT));
    close(plant.value("oee_quality", "m1"), 0.96);
    // The same figure again seals nothing.
    let count = plant.results.len();
    plant.late(
        "m1",
        "good",
        SHIFT + 8 * HOUR_MS - 20_000,
        wall + 1000,
        900.0 + 960.0,
    );
    assert_eq!(plant.results.len(), count);
    // Older than the windows kept: counted, nothing changes.
    let mut strict = settings();
    strict.windows_kept = 0;
    let mut plant = Plant::new(strict);
    plant.machine("m1");
    plant.shift("m1", 1000.0, 950.0, 250.0);
    plant.next_shift("m1");
    let count = plant.results.len();
    plant.late(
        "m1",
        "good",
        SHIFT + 8 * HOUR_MS - 30_000,
        wall,
        900.0 + 960.0,
    );
    assert_eq!(plant.results.len(), count);
    assert_eq!(plant.engine.health().too_late, 1);
}

fn delivery(id: &str, at: i64, payload: &str) -> Record {
    let part = |s: &str| IdentityPart::new(s).unwrap();
    let payload = payload.as_bytes().to_vec();
    Record::of(&BusinessObservation {
        identity: ObservationIdentity {
            scope: part("site-a"),
            instance: part("erp"),
            entity_kind: part("delivery"),
            external_id: part(id),
            revision: Revision::Native(part("r1")),
        },
        config_digest: Hash32::from_bytes([7; 32]),
        source_updated_at_ms: Some(at),
        received_at: TimestampMs::new(at + 1000),
        operation: Operation::Upsert,
        payload_kind: PayloadKind::Json,
        content_digest: content_digest(Operation::Upsert, PayloadKind::Json, &payload).unwrap(),
        payload,
    })
    .unwrap()
}

#[test]
fn otif_from_business_records() {
    let mut plant = Plant::new(settings());
    let field = |f: &str| Source::Business {
        scope: Some("site-a".into()),
        entity_kind: "delivery".into(),
        field: f.into(),
    };
    plant
        .engine
        .bind(Instance {
            name: "site-a".into(),
            inputs: [
                ("on_time", field("/on_time")),
                ("in_full", field("/in_full")),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
            members: Vec::new(),
        })
        .unwrap();
    for (i, (on_time, in_full)) in [(true, true), (true, false), (false, true), (true, true)]
        .into_iter()
        .enumerate()
    {
        plant.seal(delivery(
            &format!("d{i}"),
            DAY + (8 + i as i64) * HOUR_MS,
            &format!("{{\"on_time\": {on_time}, \"in_full\": {in_full}}}"),
        ));
    }
    plant.seal(delivery(
        "next",
        DAY + 24 * HOUR_MS + 2 * HOUR_MS,
        "{\"on_time\": true, \"in_full\": true}",
    ));
    close(plant.value("otif", "site-a"), 50.0);
    let otif = plant.result("otif", "site-a");
    assert_eq!(
        (otif.from_ms, otif.to_ms, otif.readings),
        (DAY, DAY + 24 * HOUR_MS, 8)
    );
    // A record without the field makes its day a gap, with the reason.
    plant.seal(delivery(
        "d9",
        DAY + 24 * HOUR_MS + 3 * HOUR_MS,
        "{\"on_time\": true}",
    ));
    plant.seal(delivery("d10", DAY + 48 * HOUR_MS + HOUR_MS, "not json"));
    plant.seal(delivery(
        "d11",
        DAY + 48 * HOUR_MS + 2 * HOUR_MS,
        "{\"on_time\": true, \"in_full\": true}",
    ));
    assert!(
        plant
            .gap("otif", "site-a")
            .starts_with("in_full has a reading that is bad or not a number")
    );
    assert_eq!(plant.engine.health().unreadable, 1);
}

#[test]
fn mtbf_per_week() {
    let mut plant = Plant::new(settings());
    plant.machine("m1");
    let week = DAY.div_euclid(7 * 24 * HOUR_MS) * 7 * 24 * HOUR_MS;
    plant.read("m1", "state", week, 1.0);
    for start in [week + 24 * HOUR_MS, week + 72 * HOUR_MS] {
        plant.read("m1", "state", start, 4.0);
        plant.read("m1", "state", start + HOUR_MS, 1.0);
    }
    plant.read("m1", "state", week + 7 * 24 * HOUR_MS + 2 * MINUTE_MS, 1.0);
    // 168 h less 2 h of faults, over 2 faults.
    close(plant.value("mtbf", "m1"), 83.0);
}

#[test]
fn an_input_with_more_readings_than_kept_makes_its_window_a_gap() {
    let mut small = settings();
    small.samples_per_input = 4;
    let mut plant = Plant::new(small);
    plant.machine("m1");
    for i in 0..10 {
        plant.read("m1", "total", SHIFT + i * MINUTE_MS, 1000.0 + i as f64);
    }
    plant.read("m1", "good", SHIFT, 1.0);
    plant.read("m1", "good", SHIFT + HOUR_MS, 2.0);
    plant.next_shift("m1");
    assert_eq!(
        plant.gap("oee_quality", "m1"),
        "more readings of total in the window than kept (samples_per_input)"
    );
    assert!(plant.engine.health().overflowed > 0);
}

#[test]
fn bindings_are_checked() {
    let mut plant = Plant::new(settings());
    let bind = |inputs: Vec<(&str, Source)>, members: Vec<&str>| Instance {
        name: "m".into(),
        inputs: inputs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        members: members.into_iter().map(str::to_owned).collect(),
    };
    for (instance, why) in [
        (
            bind(vec![("nothing", Source::Fixed(1.0))], vec![]),
            "no pack has an input nothing",
        ),
        (
            bind(vec![("state", Source::Fixed(1.0))], vec![]),
            "a fixed value",
        ),
        (
            bind(vec![("ideal_cycle", Source::Fixed(f64::NAN))], vec![]),
            "a fixed value",
        ),
        (
            bind(
                vec![(
                    "on_time",
                    Source::Business {
                        scope: None,
                        entity_kind: "d".into(),
                        field: "on_time".into(),
                    },
                )],
                vec![],
            ),
            "JSON pointer",
        ),
        (
            bind(vec![], vec!["m"]),
            "a member is another named instance",
        ),
    ] {
        assert!(
            plant
                .engine
                .bind(instance)
                .unwrap_err()
                .to_string()
                .contains(why)
        );
    }
    let mut one = settings();
    one.max_instances = 1;
    let mut plant = Plant::new(one);
    plant.machine("a");
    assert!(
        plant
            .engine
            .bind(bind(vec![], vec![]))
            .unwrap_err()
            .to_string()
            .contains("more than 1 instances")
    );
}

#[test]
fn the_look_budget_and_checkpoint_answer() {
    let mut plant = Plant::new(settings());
    plant.machine("m1");
    plant.read("m1", "state", SHIFT, 1.0);
    plant.read("m1", "state", SHIFT + 2 * HOUR_MS, 4.0);
    let last = plant.read("m1", "state", SHIFT + 4 * HOUR_MS, 1.0);
    let look = plant.engine.look("oee_availability", "m1").unwrap();
    assert!(look.sealed.is_none());
    let (from, to, outcome) = look.open.unwrap();
    assert_eq!((from, to), (SHIFT, SHIFT + 4 * HOUR_MS));
    assert!(matches!(outcome, Outcome::Value { value, .. } if (value - 0.5).abs() < 1e-9));
    assert_eq!(plant.engine.checkpoint(), Some(last));
    assert_eq!(plant.engine.now(), Some(SHIFT + 4 * HOUR_MS));
    assert_eq!(plant.engine.budget().windows_kept, settings().windows_kept);
    assert!(plant.engine.look("nothing", "m1").is_none());
}

#[test]
fn results_are_sealed_and_read_back_as_a_named_kind() {
    let record = FormulaRecord::Result(FormulaResult {
        formula: "f".into(),
        digest: Hash32::from_bytes([1; 32]),
        instance: "m1".into(),
        from_ms: 0,
        to_ms: 10,
        revision: 2,
        outcome: Outcome::Value {
            value: 0.5,
            unit: "%".into(),
            uncertain: true,
        },
        readings: 3,
        last_seq: 9,
    });
    let gap = FormulaRecord::Result(FormulaResult {
        outcome: Outcome::Gap("why".into()),
        ..match &record {
            FormulaRecord::Result(r) => r.clone(),
        }
    });
    let mut chain = Chain::new(log());
    for r in [record, gap] {
        let sealed = chain.append(Record::of(&r).unwrap()).unwrap();
        let back = kyubi_core::Envelope::decode(&sealed.to_bytes()).unwrap();
        assert!(owners()[0].owns(&back.record().kind()));
        assert_eq!(back.open::<FormulaRecord>().unwrap().unwrap(), r);
    }
    let bad = FormulaRecord::Result(FormulaResult {
        formula: String::new(),
        digest: Hash32::from_bytes([1; 32]),
        instance: "m1".into(),
        from_ms: 0,
        to_ms: 10,
        revision: 0,
        outcome: Outcome::Gap("x".into()),
        readings: 0,
        last_seq: 0,
    });
    assert!(Record::of(&bad).is_err());
}

#[test]
fn every_shipped_formula_pack_reads_the_same_from_toml_and_from_strict_yaml() {
    let limits = kyubi_strict::Limits::shipped();
    let dir = repo("config/formulas");
    let mut tomls = Vec::new();
    let mut yamls = Vec::new();
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    names.sort();
    for path in names {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        let yaml = kyubi_strict::to_yaml(
            &kyubi_strict::parse(&text, kyubi_strict::Format::Toml, limits).unwrap(),
        );
        yamls.push((name.replace(".toml", ".yaml"), yaml));
        tomls.push((name, text));
    }
    let from_toml = Catalogue::load(&tomls, &units(), &settings()).unwrap();
    let from_yaml = Catalogue::load(&yamls, &units(), &settings()).unwrap();
    // The same model: every formula, input and unit, in the same order.
    assert_eq!(format!("{from_toml:?}"), format!("{from_yaml:?}"));
    // A YAML pack with a key twice is refused at its line.
    let twice = vec![(
        "x.yaml".to_owned(),
        "edition: \"1\"\nedition: \"2\"\n".to_owned(),
    )];
    let error = Catalogue::load(&twice, &units(), &settings())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("line 2") && error.contains("written twice"),
        "{error}"
    );
}

/// Statistics of state inputs whose meanings come from the site's model (the shipped example
/// pack for hourly pump figures).
mod statistics {
    use super::*;

    const HOUR: i64 = DAY + 10 * HOUR_MS;

    fn meanings(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(r, m)| ((*r).to_owned(), (*m).to_owned()))
            .collect()
    }

    /// The model of most sites: 0 stopped, 1 running, 2 fault; run feedback 1 or 0.
    const STATUS: [(&str, &str); 3] = [("0", "stopped"), ("1", "running"), ("2", "fault")];
    const CONFIRM: [(&str, &str); 2] = [("1", "confirmed"), ("0", "not_confirmed")];

    fn bind(plant: &mut Plant, name: &str, status: &[(&str, &str)], confirm: bool) {
        let mut inputs = vec![(
            "status".to_owned(),
            Source::Meanings {
                channel: channel(name, "status").id(),
                meanings: meanings(status),
            },
        )];
        if confirm {
            inputs.push((
                "run_confirm".to_owned(),
                Source::Meanings {
                    channel: channel(name, "confirm").id(),
                    meanings: meanings(&CONFIRM),
                },
            ));
            inputs.push(("confirm_tolerance".to_owned(), Source::Fixed(60.0)));
        }
        plant
            .engine
            .bind(Instance {
                name: name.into(),
                inputs: inputs.into_iter().collect(),
                members: Vec::new(),
            })
            .unwrap();
    }

    /// One hour: stopped, running from :10, a fault :20-:25, stopped, running again from :30.
    /// `codes` are this site's raw values for stopped, running and fault.
    fn hour(plant: &mut Plant, name: &str, codes: [f64; 3]) -> Vec<u64> {
        let [stopped, running, fault] = codes;
        [
            (0, stopped),
            (10, running),
            (20, fault),
            (25, stopped),
            (30, running),
        ]
        .iter()
        .map(|(m, v)| plant.read(name, "status", HOUR + m * MINUTE_MS, *v))
        .collect()
    }

    fn confirm(plant: &mut Plant, name: &str, on: &[(i64, f64)]) {
        for (m, v) in on {
            plant.read(name, "confirm", HOUR + m * MINUTE_MS, *v);
        }
    }

    /// Event time past the hour's end and the settle time.
    fn close_hour(plant: &mut Plant, name: &str, running: f64) {
        plant.read(name, "status", HOUR + 65 * MINUTE_MS, running);
    }

    #[test]
    fn hourly_figures_per_pump_with_meanings_from_the_model() {
        let mut plant = Plant::new(settings());
        bind(&mut plant, "p1", &STATUS, true);
        hour(&mut plant, "p1", [0.0, 1.0, 2.0]);
        confirm(
            &mut plant,
            "p1",
            &[(0, 0.0), (10, 1.0), (20, 0.0), (30, 1.0)],
        );
        close_hour(&mut plant, "p1", 1.0);
        assert_eq!(plant.value("pump_starts", "p1"), 2.0);
        close(plant.value("pump_run_time", "p1"), 40.0);
        close(plant.value("pump_fault_time", "p1"), 5.0);
        close(plant.value("pump_duty_cycle", "p1"), 40.0 / 60.0 * 100.0);
        assert_eq!(plant.value("pump_faults", "p1"), 1.0);
        assert_eq!(plant.value("pump_run_mismatch", "p1"), 0.0);
        assert!(plant.results.iter().all(|r| r.from_ms == HOUR));
        // Another site's controller writes 3 stopped, 7 running, 4 fault: only its model says
        // so, and the figures are the same.
        bind(
            &mut plant,
            "p2",
            &[("3", "stopped"), ("7", "running"), ("4", "fault")],
            true,
        );
        hour(&mut plant, "p2", [3.0, 7.0, 4.0]);
        // Its run feedback says running for 15 minutes only: beyond the minute of tolerance.
        confirm(&mut plant, "p2", &[(0, 0.0), (10, 1.0), (25, 0.0)]);
        close_hour(&mut plant, "p2", 7.0);
        assert_eq!(plant.value("pump_starts", "p2"), 2.0);
        close(plant.value("pump_run_time", "p2"), 40.0);
        assert_eq!(plant.value("pump_run_mismatch", "p2"), 1.0);
    }

    #[test]
    fn a_pump_without_run_feedback_has_no_cross_check_and_says_why() {
        let mut plant = Plant::new(settings());
        bind(&mut plant, "p1", &STATUS, false);
        hour(&mut plant, "p1", [0.0, 1.0, 2.0]);
        close_hour(&mut plant, "p1", 1.0);
        close(plant.value("pump_run_time", "p1"), 40.0);
        let why = plant.gap("pump_run_mismatch", "p1");
        assert!(why.contains("is not bound"), "{why}");
    }

    #[test]
    fn a_group_duty_cycle_is_its_run_time_over_its_hours_never_a_mean_of_percentages() {
        let mut plant = Plant::new(settings());
        bind(&mut plant, "p1", &STATUS, false);
        bind(&mut plant, "p2", &STATUS, false);
        plant
            .engine
            .bind(Instance {
                name: "station".into(),
                inputs: BTreeMap::new(),
                members: vec!["p1".into(), "p2".into()],
            })
            .unwrap();
        hour(&mut plant, "p1", [0.0, 1.0, 2.0]);
        // p2 runs 20 minutes: from :40.
        plant.read("p2", "status", HOUR, 0.0);
        plant.read("p2", "status", HOUR + 40 * MINUTE_MS, 1.0);
        close_hour(&mut plant, "p1", 1.0);
        close_hour(&mut plant, "p2", 1.0);
        close(
            plant.value("pumps_duty_cycle", "station"),
            60.0 / 120.0 * 100.0,
        );
    }

    #[test]
    fn gaps_and_values_without_a_meaning_are_gaps_with_their_reason() {
        let mut plant = Plant::new(settings());
        bind(&mut plant, "gapped", &STATUS, false);
        hour(&mut plant, "gapped", [0.0, 1.0, 2.0]);
        plant.seal(Record::DataGap(DataGap {
            channel: channel("gapped", "status").id(),
            cause: GapCause::Disconnected,
            last_seen: TimestampMs::new(HOUR + 35 * MINUTE_MS),
            detected_at: TimestampMs::new(HOUR + 36 * MINUTE_MS),
            lost: None,
        }));
        plant.read("gapped", "status", HOUR + 45 * MINUTE_MS, 1.0);
        close_hour(&mut plant, "gapped", 1.0);
        let why = plant.gap("pump_run_time", "gapped");
        assert!(why.contains("status has a sealed gap"), "{why}");
        // A value the model gives no meaning: named with its record.
        bind(&mut plant, "odd", &STATUS, false);
        plant.read("odd", "status", HOUR, 0.0);
        let odd = plant.read("odd", "status", HOUR + 5 * MINUTE_MS, 9.0);
        close_hour(&mut plant, "odd", 1.0);
        let why = plant.gap("pump_starts", "odd");
        assert!(
            why.contains("status reads 9") && why.contains(&odd.to_string()),
            "{why}"
        );
    }

    #[test]
    fn late_and_out_of_order_readings_recompute_only_their_hour() {
        // Out of order before the hour closes: the same figures as in order.
        let mut ordered = Plant::new(settings());
        bind(&mut ordered, "p1", &STATUS, false);
        hour(&mut ordered, "p1", [0.0, 1.0, 2.0]);
        close_hour(&mut ordered, "p1", 1.0);
        let mut shuffled = Plant::new(settings());
        bind(&mut shuffled, "p1", &STATUS, false);
        for (m, v) in [(30, 1.0), (0, 0.0), (25, 0.0), (10, 1.0), (20, 2.0)] {
            shuffled.read("p1", "status", HOUR + m * MINUTE_MS, v);
        }
        close_hour(&mut shuffled, "p1", 1.0);
        for f in [
            "pump_starts",
            "pump_run_time",
            "pump_fault_time",
            "pump_faults",
        ] {
            close(shuffled.value(f, "p1"), ordered.value(f, "p1"));
        }
        // A fault from :59, received at 1:03:30 (within the trusted skew), arrives after the
        // hour was sealed: a new revision of what it changes, nothing else.
        let before = ordered.results.len();
        ordered.late(
            "p1",
            "status",
            HOUR + 59 * MINUTE_MS,
            HOUR + 63 * MINUTE_MS + 30_000,
            2.0,
        );
        let new = &ordered.results[before..];
        assert!(!new.is_empty() && new.iter().all(|r| r.revision == 1 && r.from_ms == HOUR));
        assert!(new.iter().all(|r| r.formula != "pump_starts"), "{new:?}");
        close(ordered.value("pump_run_time", "p1"), 39.0);
        close(ordered.value("pump_fault_time", "p1"), 6.0);
        assert_eq!(ordered.value("pump_faults", "p1"), 2.0);
    }

    #[test]
    fn after_a_restart_nothing_already_sealed_is_sealed_again() {
        let mut first = Plant::new(settings());
        bind(&mut first, "p1", &STATUS, true);
        hour(&mut first, "p1", [0.0, 1.0, 2.0]);
        confirm(
            &mut first,
            "p1",
            &[(0, 0.0), (10, 1.0), (20, 0.0), (30, 1.0)],
        );
        close_hour(&mut first, "p1", 1.0);
        let sealed = first.results.clone();
        assert!(sealed.len() >= 6);
        // A restart: a new engine reads back what was sealed, then the log again from the start.
        let mut again = Formulas::new(Arc::new(shipped()), settings(), log());
        for r in &sealed {
            again.remember(r);
        }
        let mut replay = Plant::new(settings());
        replay.engine = again;
        bind(&mut replay, "p1", &STATUS, true);
        hour(&mut replay, "p1", [0.0, 1.0, 2.0]);
        confirm(
            &mut replay,
            "p1",
            &[(0, 0.0), (10, 1.0), (20, 0.0), (30, 1.0)],
        );
        close_hour(&mut replay, "p1", 1.0);
        assert!(
            replay.results.is_empty(),
            "sealed twice: {:?}",
            replay.results
        );
        // A result of another version of the formula is not trusted.
        let mut other = Formulas::new(Arc::new(shipped()), settings(), log());
        let mut changed = sealed[0].clone();
        changed.digest = Hash32::from_bytes([9; 32]);
        other.remember(&changed);
        let mut fresh = Plant::new(settings());
        fresh.engine = other;
        bind(&mut fresh, "p1", &STATUS, false);
        hour(&mut fresh, "p1", [0.0, 1.0, 2.0]);
        close_hour(&mut fresh, "p1", 1.0);
        assert!(!fresh.results.is_empty());
    }

    #[test]
    fn hostile_meanings_are_refused_with_the_reason() {
        let input = |body: &str| format!("edition = \"t\"\n[inputs.s]\ntitle = \"t\"\n{body}\n");
        for (pack, why) in [
            (input("meanings = [\"a\", \"a\"]"), "listed twice"),
            (input("meanings = [\"\"]"), "a meaning is named"),
            (
                input("meanings = [\"a\"]\nstates = { \"1\" = \"a\" }"),
                "one of them",
            ),
            (input("meanings = [\"a\"]\nunit = \"s\""), "one of them"),
        ] {
            let error = refusal(&pack);
            assert!(error.contains(why), "{error}");
        }
        let many = format!(
            "meanings = [{}]",
            (0..=settings().max_meanings)
                .map(|i| format!("\"m{i}\""))
                .collect::<Vec<_>>()
                .join(", ")
        );
        assert!(refusal(&input(&many)).contains("more than"));
        // Bindings: a meaning the pack does not name, a plain channel for model meanings, a
        // number input given meanings, none at all.
        let mut plant = Plant::new(settings());
        let try_bind = |plant: &mut Plant, name: &str, input: &str, source: Source| {
            plant
                .engine
                .bind(Instance {
                    name: name.into(),
                    inputs: [(input.to_owned(), source)].into_iter().collect(),
                    members: Vec::new(),
                })
                .unwrap_err()
                .to_string()
        };
        let id = channel("p", "status").id();
        for (input, source, why) in [
            (
                "status",
                Source::Meanings {
                    channel: id,
                    meanings: meanings(&[("1", "jogging")]),
                },
                "not one of its meanings",
            ),
            ("status", Source::Channel(id), "come from the model"),
            (
                "confirm_tolerance",
                Source::Meanings {
                    channel: id,
                    meanings: meanings(&[("1", "running")]),
                },
                "only a state input",
            ),
            (
                "status",
                Source::Meanings {
                    channel: id,
                    meanings: BTreeMap::new(),
                },
                "raw values with their meanings",
            ),
        ] {
            let error = try_bind(&mut plant, "p", input, source);
            assert!(error.contains(why), "{error}");
        }
    }

    #[test]
    fn ten_thousand_pumps_an_hour_stay_within_their_bounds() {
        let mut s = settings();
        s.max_instances = 10_000;
        let mut plant = Plant::new(s);
        let started = std::time::Instant::now();
        for p in 0..10_000 {
            bind(&mut plant, &format!("p{p}"), &STATUS, false);
        }
        for p in 0..10_000 {
            hour(&mut plant, &format!("p{p}"), [0.0, 1.0, 2.0]);
        }
        for p in 0..10_000 {
            close_hour(&mut plant, &format!("p{p}"), 1.0);
        }
        let took = started.elapsed();
        // Six figures per pump for the hour, each sealed once.
        assert_eq!(plant.results.len(), 10_000 * 6);
        // Bound written here: 70 000 readings and 60 000 results in under two minutes even in a
        // debug build on a small machine.
        assert!(took < std::time::Duration::from_secs(120), "{took:?}");
        // The instance cap holds: the next pump is refused, never silently dropped.
        let error = plant
            .engine
            .bind(Instance {
                name: "one-more".into(),
                inputs: BTreeMap::new(),
                members: Vec::new(),
            })
            .unwrap_err()
            .to_string();
        assert!(error.contains("more than 10000 instances"), "{error}");
    }
}

/// The formula engine on the engine bus: results sealed in its own log; after a restart the
/// log is read back first and nothing already sealed is sealed again.
mod on_the_bus {
    use super::*;
    use kyubi_core::testing::InMemoryLogStore;
    use kyubi_core::{LogStore, RowReader};
    use kyubi_engine::Engine as _;

    const HOUR: i64 = DAY + 10 * HOUR_MS;

    fn bus_settings() -> BusSettings {
        settings().bus.expect("config/formula.toml has [bus]")
    }

    fn engine() -> FormulaEngine {
        let mut formulas = Formulas::new(Arc::new(shipped()), settings(), log());
        formulas
            .bind(Instance {
                name: "p1".into(),
                inputs: [(
                    "status".to_owned(),
                    Source::Meanings {
                        channel: channel("p1", "status").id(),
                        meanings: [("0", "stopped"), ("1", "running"), ("2", "fault")]
                            .iter()
                            .map(|(r, m)| ((*r).to_owned(), (*m).to_owned()))
                            .collect(),
                    },
                )]
                .into_iter()
                .collect(),
                members: Vec::new(),
            })
            .unwrap();
        FormulaEngine::new(formulas, log(), &bus_settings()).unwrap()
    }

    fn reading(at: i64, value: f64) -> Record {
        Record::RawPayload(RawReading {
            channel: channel("p1", "status"),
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

    async fn raw() -> kyubi_engine::Logs {
        let mut store = InMemoryLogStore::new(log());
        let rows = [
            (0, 0.0),
            (10, 1.0),
            (20, 2.0),
            (25, 0.0),
            (30, 1.0),
            (65, 1.0),
        ]
        .iter()
        .map(|(m, v)| reading(HOUR + m * MINUTE_MS, *v))
        .collect();
        store.append(rows).await.unwrap();
        kyubi_engine::Logs::from([(log(), Arc::new(store) as Arc<dyn RowReader>)])
    }

    async fn results(out: &InMemoryLogStore) -> Vec<FormulaResult> {
        out.rows_since(None, kyubi_core::Limit::new(10_000).unwrap())
            .await
            .unwrap()
            .iter()
            .filter_map(|e| match e.open::<FormulaRecord>() {
                Some(Ok(FormulaRecord::Result(r))) => Some(r),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn results_are_sealed_in_its_own_log_and_never_twice_after_a_restart() {
        let logs = raw().await;
        let mut out = InMemoryLogStore::new(LogId::derived(EdgeId::new("edge-a").unwrap()));
        let mut first = engine();
        first.start(&logs, &mut out).await.unwrap();
        let sealed = first
            .step(TimestampMs::new(HOUR + 2 * HOUR_MS), &logs, &mut out)
            .await
            .unwrap();
        assert!(sealed >= 5, "{sealed}");
        let before = results(&out).await;
        assert!(before.iter().any(|r| r.formula == "pump_starts"
            && r.outcome
                == Outcome::Value {
                    value: 2.0,
                    unit: "1".into(),
                    uncertain: false
                }));
        // Restart: a new engine over the same raw log and its own log.
        let mut again = engine();
        again.start(&logs, &mut out).await.unwrap();
        let resealed = again
            .step(TimestampMs::new(HOUR + 2 * HOUR_MS), &logs, &mut out)
            .await
            .unwrap();
        assert_eq!(
            resealed,
            0,
            "sealed twice: {:?}",
            &results(&out).await[before.len()..]
        );
        assert!(again.held_bytes() > 0);
        assert_eq!(again.name(), "formulas");
        assert!(again.results().contains("FormulaResult"));
    }
}

/// The same engine on another asset: a conveyor pack written only in this test (idle, running,
/// down; availability recomputed from its parts), with the meanings from a site's model. No code
/// knows either asset.
mod another_asset {
    use super::*;

    const HOUR: i64 = DAY + 10 * HOUR_MS;

    const CONVEYOR: &str = r#"
edition = "conveyor-example-1"

[inputs.mode]
title = "What the conveyor is doing"
meanings = ["idle", "running", "down"]
hold = "1d"

[units.min]
dimension = "time"
factor = 60.0
offset = 0.0
aliases = []
display = "minutes"

[[formula]]
id = "belt_running"
title = "Running time"
unit = "min"
window = "1h"
expression = "time_in(mode, 'running', window)"

[[formula]]
id = "belt_down"
title = "Down time"
unit = "min"
window = "1h"
expression = "time_in(mode, 'down', window)"

[[formula]]
id = "belt_stops"
title = "Times it went down"
unit = "1"
window = "1h"
expression = "count_of(mode, 'down', window)"

[[formula]]
id = "belt_availability"
title = "Availability: running over running and down, from its parts"
unit = "%"
window = "1h"
expression = "belt_running / (belt_running + belt_down)"

[[formula]]
id = "line_availability"
title = "Line availability: all its belts' running over their running and down"
unit = "%"
window = "1h"
expression = "sum(over: things, of: belt_running) / (sum(over: things, of: belt_running) + sum(over: things, of: belt_down))"
"#;

    fn plant() -> Plant {
        let catalogue = Catalogue::load(
            &[("conveyor.toml".into(), CONVEYOR.into())],
            &units(),
            &settings(),
        )
        .unwrap();
        Plant {
            chain: Chain::new(log()),
            engine: Formulas::new(Arc::new(catalogue), settings(), log()),
            results: Vec::new(),
        }
    }

    /// This site's controller writes 10 idle, 20 running, 99 down.
    fn belt(plant: &mut Plant, name: &str) {
        plant
            .engine
            .bind(Instance {
                name: name.into(),
                inputs: [(
                    "mode".to_owned(),
                    Source::Meanings {
                        channel: channel(name, "mode").id(),
                        meanings: [("10", "idle"), ("20", "running"), ("99", "down")]
                            .iter()
                            .map(|(r, m)| ((*r).to_owned(), (*m).to_owned()))
                            .collect(),
                    },
                )]
                .into_iter()
                .collect(),
                members: Vec::new(),
            })
            .unwrap();
    }

    #[test]
    fn a_conveyor_pack_runs_on_the_same_engine_with_its_own_meanings() {
        let mut plant = plant();
        belt(&mut plant, "c1");
        belt(&mut plant, "c2");
        plant
            .engine
            .bind(Instance {
                name: "line".into(),
                inputs: BTreeMap::new(),
                members: vec!["c1".into(), "c2".into()],
            })
            .unwrap();
        // c1: idle, running from :00 to :45, down :45-:60 -> 45 running, 15 down.
        plant.read("c1", "mode", HOUR, 20.0);
        plant.read("c1", "mode", HOUR + 45 * MINUTE_MS, 99.0);
        // c2: idle :00-:30, running :30-:60 -> 30 running, 0 down.
        plant.read("c2", "mode", HOUR, 10.0);
        plant.read("c2", "mode", HOUR + 30 * MINUTE_MS, 20.0);
        plant.read("c1", "mode", HOUR + 65 * MINUTE_MS, 20.0);
        plant.read("c2", "mode", HOUR + 65 * MINUTE_MS, 20.0);
        close(plant.value("belt_running", "c1"), 45.0);
        close(plant.value("belt_down", "c1"), 15.0);
        assert_eq!(plant.value("belt_stops", "c1"), 1.0);
        close(plant.value("belt_availability", "c1"), 75.0);
        close(plant.value("belt_availability", "c2"), 100.0);
        // From its parts: 75 running over 90 running and down, not the mean of 75 % and 100 %.
        close(
            plant.value("line_availability", "line"),
            75.0 / 90.0 * 100.0,
        );
        // A value this site's model gives no meaning is a gap, as for any asset.
        belt(&mut plant, "c3");
        plant.read("c3", "mode", HOUR, 20.0);
        plant.read("c3", "mode", HOUR + 10 * MINUTE_MS, 1.0);
        plant.read("c3", "mode", HOUR + 65 * MINUTE_MS, 20.0);
        assert!(plant.gap("belt_running", "c3").contains("mode reads 1"));
    }
}
