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
use kyubi_profiler::read::Feed;
use kyubi_rules_lang::pack::Pack as Units;
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

const H: i64 = 3_600_000;
const MIN: i64 = 60_000;
/// Midnight UTC of one day; the shift runs 06:00 to 14:00.
const DAY: i64 = 19_700 * 24 * H;
const SHIFT: i64 = DAY + 6 * H;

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
        self.machine_with(name, BTreeMap::new()).unwrap();
    }

    fn machine_with(
        &mut self,
        name: &str,
        attributes: BTreeMap<String, String>,
    ) -> Result<(), Unbound> {
        let inputs = [
            ("state", Source::Channel(channel(name, "state").id())),
            ("total", Source::Channel(channel(name, "total").id())),
            ("good", Source::Channel(channel(name, "good").id())),
            ("energy", Source::Channel(channel(name, "energy").id())),
            ("ideal_cycle", Source::Fixed(20.0)),
        ];
        self.engine.bind(Instance {
            name: name.into(),
            inputs: inputs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
            members: Vec::new(),
            attributes,
            ..Default::default()
        })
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
        self.read(name, "state", s + 4 * H, 4.0);
        self.read(name, "state", s + 4 * H + 30 * MIN, 1.0);
        self.read(name, "state", s + 6 * H, 3.0);
        self.read(name, "state", s + 7 * H, 1.0);
        self.read(name, "total", s + 8 * H - MIN, 1000.0 + made);
        self.read(name, "good", s + 8 * H - MIN, 900.0 + good);
        self.read(name, "energy", s + 8 * H - MIN, 500.0 + kwh);
    }

    /// Event time moves past the shift's end and its settle time.
    fn next_shift(&mut self, name: &str) {
        self.read(name, "state", SHIFT + 8 * H + 5 * MIN, 1.0);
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
    assert_eq!(order.len(), 10);
    let oee = catalogue.formula("oee").unwrap();
    assert_eq!(oee.window_start(SHIFT + 3 * H), SHIFT);
    assert_eq!(oee.window_start(SHIFT - 1), SHIFT - 8 * H);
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
        (one("a", "%", "8h", "time_in(state, 'running', window) > window_length"), "a formula gives a number"),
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
            format!(
                "{}{}",
                one("q", "1", "8h", "delta(good, window) / delta(total, window)"),
                one("a", "%", "8h", "mean(over: things, of: q)").replace("edition = \"t\"\n", "")
            ),
            "averages q, a ratio, over members",
        ),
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
            ..Default::default()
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
    // The line from its parts: good parts' ideal time over planned time, summed over machines.
    close(
        plant.value("line_oee", "line-1"),
        (20.0 * 950.0 + 20.0 * 1170.0) / (2.0 * 7.0 * 3600.0) * 100.0,
    );
    close(plant.value("energy_per_unit", "m1"), 0.25);
    let oee = plant.result("oee", "m1");
    assert_eq!(
        (oee.from_ms, oee.to_ms, oee.revision),
        (SHIFT, SHIFT + 8 * H, 0)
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
    plant.read("idle", "total", SHIFT + H, 10.0);
    // A sealed gap in the state channel.
    plant.shift("gapped", 100.0, 90.0, 1.0);
    plant.seal(Record::DataGap(DataGap {
        channel: channel("gapped", "state").id(),
        cause: GapCause::Disconnected,
        last_seen: TimestampMs::new(SHIFT + 7 * H),
        detected_at: TimestampMs::new(SHIFT + 7 * H + MIN),
    }));
    plant.read("gapped", "state", SHIFT + 7 * H + 20 * MIN, 1.0);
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
    let wall = SHIFT + 8 * H + 4 * MIN;
    plant.late("m1", "good", SHIFT + 8 * H - 30_000, wall, 900.0 + 960.0);
    let new = &plant.results[before..];
    let names = new.iter().map(|r| r.formula.as_str()).collect::<Vec<_>>();
    assert_eq!(
        names,
        ["oee_quality", "good_time", "oee"],
        "only what reads the good count"
    );
    assert!(new.iter().all(|r| r.revision == 1 && r.from_ms == SHIFT));
    close(plant.value("oee_quality", "m1"), 0.96);
    // The same figure again seals nothing.
    let count = plant.results.len();
    plant.late(
        "m1",
        "good",
        SHIFT + 8 * H - 20_000,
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
    plant.late("m1", "good", SHIFT + 8 * H - 30_000, wall, 900.0 + 960.0);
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
        filter: BTreeMap::new(),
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
            ..Default::default()
        })
        .unwrap();
    for (i, (on_time, in_full)) in [(true, true), (true, false), (false, true), (true, true)]
        .into_iter()
        .enumerate()
    {
        plant.seal(delivery(
            &format!("d{i}"),
            DAY + (8 + i as i64) * H,
            &format!("{{\"on_time\": {on_time}, \"in_full\": {in_full}}}"),
        ));
    }
    plant.seal(delivery(
        "next",
        DAY + 24 * H + 2 * H,
        "{\"on_time\": true, \"in_full\": true}",
    ));
    close(plant.value("otif", "site-a"), 50.0);
    let otif = plant.result("otif", "site-a");
    assert_eq!(
        (otif.from_ms, otif.to_ms, otif.readings),
        (DAY, DAY + 24 * H, 8)
    );
    // A record without the field makes its day a gap, with the reason.
    plant.seal(delivery("d9", DAY + 24 * H + 3 * H, "{\"on_time\": true}"));
    plant.seal(delivery("d10", DAY + 48 * H + H, "not json"));
    plant.seal(delivery(
        "d11",
        DAY + 48 * H + 2 * H,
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
    let week = DAY.div_euclid(7 * 24 * H) * 7 * 24 * H;
    plant.read("m1", "state", week, 1.0);
    for start in [week + 24 * H, week + 72 * H] {
        plant.read("m1", "state", start, 4.0);
        plant.read("m1", "state", start + H, 1.0);
    }
    plant.read("m1", "state", week + 7 * 24 * H + 2 * MIN, 1.0);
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
        plant.read("m1", "total", SHIFT + i * MIN, 1000.0 + i as f64);
    }
    plant.read("m1", "good", SHIFT, 1.0);
    plant.read("m1", "good", SHIFT + H, 2.0);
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
        ..Default::default()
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
                        filter: BTreeMap::new(),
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
    plant.read("m1", "state", SHIFT + 2 * H, 4.0);
    let last = plant.read("m1", "state", SHIFT + 4 * H, 1.0);
    let look = plant.engine.look("oee_availability", "m1").unwrap();
    assert!(look.sealed.is_none());
    let (from, to, outcome) = look.open.unwrap();
    assert_eq!((from, to), (SHIFT, SHIFT + 4 * H));
    assert!(matches!(outcome, Outcome::Value { value, .. } if (value - 0.5).abs() < 1e-9));
    assert_eq!(plant.engine.checkpoint(), Some(last));
    assert_eq!(plant.engine.now(), Some(SHIFT + 4 * H));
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

fn attrs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn a_group_takes_its_members_from_their_attributes_and_rolls_up_from_parts() {
    let mut plant = Plant::new(settings());
    // The group is bound before its machines: members are found again on every bind.
    plant
        .engine
        .bind(Instance {
            name: "centre-1".into(),
            members_where: attrs(&[("work_centre", "line-1")]),
            ..Default::default()
        })
        .unwrap();
    for (m, centre) in [("m1", "line-1"), ("m2", "line-1"), ("m3", "line-2")] {
        plant
            .machine_with(m, attrs(&[("work_centre", centre)]))
            .unwrap();
    }
    plant.shift("m1", 1000.0, 950.0, 250.0);
    plant.shift("m2", 1000.0, 500.0, 250.0);
    plant.shift("m3", 1000.0, 0.0, 250.0);
    plant.next_shift("m1");
    // m3 is in another work centre: the group is m1 and m2, from their parts.
    close(
        plant.value("line_oee", "centre-1"),
        (20.0 * 950.0 + 20.0 * 500.0) / (2.0 * 7.0 * 3600.0) * 100.0,
    );
    // A group may not grow past max_members: the bind that would do it is refused, said why.
    let mut small = settings();
    small.max_members = 1;
    let mut plant = Plant::new(small);
    plant
        .engine
        .bind(Instance {
            name: "centre-1".into(),
            members_where: attrs(&[("work_centre", "line-1")]),
            ..Default::default()
        })
        .unwrap();
    plant
        .machine_with("m1", attrs(&[("work_centre", "line-1")]))
        .unwrap();
    let refused = plant
        .machine_with("m2", attrs(&[("work_centre", "line-1")]))
        .unwrap_err();
    assert!(
        refused
            .reason
            .contains("centre-1 would have more than 1 members"),
        "{refused}"
    );
    // Too many attributes, or an empty one: refused.
    let many = (0..20).map(|i| (format!("k{i}"), "v".to_owned())).collect();
    assert!(plant.machine_with("m9", many).is_err());
    assert!(plant.machine_with("m9", attrs(&[("k", "")])).is_err());
}

#[test]
fn otif_per_customer_from_filtered_records() {
    let mut plant = Plant::new(settings());
    let field = |f: &str, customer: Option<&str>| Source::Business {
        scope: Some("site-a".into()),
        entity_kind: "delivery".into(),
        field: f.into(),
        filter: customer
            .map(|c| attrs(&[("/customer", c)]))
            .unwrap_or_default(),
    };
    for (name, customer) in [("acme", Some("acme")), ("all", None)] {
        plant
            .engine
            .bind(Instance {
                name: name.into(),
                inputs: [
                    ("on_time", field("/on_time", customer)),
                    ("in_full", field("/in_full", customer)),
                ]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
                ..Default::default()
            })
            .unwrap();
    }
    for (i, (customer, ok)) in [
        ("acme", true),
        ("acme", false),
        ("other", true),
        ("other", true),
    ]
    .into_iter()
    .enumerate()
    {
        plant.seal(delivery(
            &format!("d{i}"),
            DAY + (8 + i as i64) * H,
            &format!("{{\"customer\": \"{customer}\", \"on_time\": {ok}, \"in_full\": true}}"),
        ));
    }
    plant.seal(delivery(
        "next",
        DAY + 26 * H,
        "{\"customer\": \"acme\", \"on_time\": true, \"in_full\": true}",
    ));
    close(plant.value("otif", "acme"), 50.0);
    close(plant.value("otif", "all"), 75.0);
    // A filter that is not a JSON pointer, or too many filters: refused.
    let bad = |filter: BTreeMap<String, String>| Instance {
        name: "x".into(),
        inputs: [(
            "on_time".to_owned(),
            Source::Business {
                scope: None,
                entity_kind: "delivery".into(),
                field: "/on_time".into(),
                filter,
            },
        )]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    assert!(
        plant
            .engine
            .bind(bad(attrs(&[("customer", "acme")])))
            .is_err()
    );
    let many = (0..9).map(|i| (format!("/k{i}"), "v".to_owned())).collect();
    assert!(plant.engine.bind(bad(many)).is_err());
}

#[test]
fn a_schema_computed_field_shows_a_sealed_figure_or_says_why_not() {
    let catalog = kyubi_context::schema_pack::Catalog::load(
        &repo("context/schema"),
        std::num::NonZeroUsize::new(1_000_000).unwrap(),
    )
    .unwrap();
    let engine = catalog
        .select(&kyubi_context::schema_pack::Selection {
            directory: None,
            packs: vec!["isa95".into()],
            defaults: BTreeMap::new(),
        })
        .unwrap();
    let fields = engine
        .computed()
        .iter()
        .map(|f| (f.id.as_str(), f.formula.as_str(), f.at.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        fields,
        [
            ("equipment_oee", "oee", "equipment"),
            ("unit_oee", "line_oee", "unit")
        ]
    );
    let catalogue = shipped();
    catalogue
        .check_computed(fields.iter().map(|(id, formula, _)| (*id, *formula)))
        .unwrap();
    let why = catalogue
        .check_computed([("scrap", "scrap_rate")])
        .unwrap_err();
    assert!(
        why.to_string()
            .contains("computes scrap_rate, which no formula pack defines")
    );
    // The value for a place: the sealed figure of the instance named by its path, else a gap.
    let mut plant = Plant::new(settings());
    plant.machine("site-a/area-1/unit-1/press-1");
    let place = "site-a/area-1/unit-1/press-1";
    assert!(matches!(
        plant.engine.computed("oee", place),
        Outcome::Gap(why) if why.contains("no oee has been sealed for")
    ));
    assert!(matches!(
        plant.engine.computed("oee", "site-a/area-1/unit-9"),
        Outcome::Gap(why) if why.contains("is not bound to any formula")
    ));
    assert!(matches!(
        plant.engine.computed("scrap_rate", place),
        Outcome::Gap(why) if why.contains("no formula pack defines scrap_rate")
    ));
    plant.shift(place, 1000.0, 950.0, 250.0);
    plant.next_shift(place);
    assert!(matches!(
        plant.engine.computed("oee", place),
        Outcome::Value { value, .. } if (value - plant.value("oee", place)).abs() < 1e-9
    ));
}

#[test]
fn a_figure_explains_what_it_read_and_a_window_replays_without_sealing() {
    let mut plant = Plant::new(settings());
    for m in ["m1", "m2"] {
        plant.machine(m);
    }
    plant
        .engine
        .bind(Instance {
            name: "line-1".into(),
            members: vec!["m1".into(), "m2".into()],
            ..Default::default()
        })
        .unwrap();
    plant.shift("m1", 1000.0, 950.0, 250.0);
    plant.shift("m2", 1000.0, 500.0, 250.0);
    plant.next_shift("m1");
    let at = SHIFT + H;
    // A roll-up: each part per member.
    let why = plant.engine.explain("line_oee", "line-1", at).unwrap();
    assert!(why.sealed);
    assert_eq!((why.from_ms, why.to_ms), (SHIFT, SHIFT + 8 * H));
    let lines = why
        .because
        .iter()
        .map(|b| (b.name.as_str(), b.of.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            ("good_time", "m1"),
            ("good_time", "m2"),
            ("planned_time", "m1"),
            ("planned_time", "m2")
        ]
    );
    assert_eq!(why.because[0].what, "19000 s");
    // A machine figure: its inputs, with readings in the window.
    let why = plant.engine.explain("oee_quality", "m1", at).unwrap();
    assert!(
        why.because
            .iter()
            .any(|b| b.name == "good" && b.what.starts_with("2 readings, the last 1850"))
    );
    // Replay gives the sealed figure again and seals nothing.
    let count = plant.results.len();
    assert_eq!(
        plant.engine.replay("oee", "m1", at).unwrap(),
        plant.result("oee", "m1").outcome
    );
    assert_eq!(plant.engine.take().len(), 0);
    assert_eq!(plant.results.len(), count);
    // The open window: not sealed, computed from what is kept so far.
    let open = plant
        .engine
        .explain("oee", "m1", SHIFT + 8 * H + MIN)
        .unwrap();
    assert!(!open.sealed);
    // Unknown names: nothing to explain.
    assert!(plant.engine.explain("nothing", "m1", at).is_none());
    assert!(plant.engine.replay("oee", "nobody", at).is_none());
    // Lines beyond explain_items are counted, not shown.
    let mut tight = settings();
    tight.explain_items = 1;
    let mut plant = Plant::new(tight);
    plant.machine("m1");
    plant.shift("m1", 1000.0, 950.0, 250.0);
    plant.next_shift("m1");
    let why = plant.engine.explain("oee", "m1", at).unwrap();
    assert_eq!((why.because.len(), why.not_shown), (1, 2));
}
