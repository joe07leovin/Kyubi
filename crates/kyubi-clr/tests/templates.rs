//! The template model (hole 60, B8 and B9): the CLR writer builds a metrics output's template
//! definitions, instances, engineering properties and the birth metric of a point with no record
//! yet from the sealed context set under the profile's `[templates]`; every refusal of the model
//! is the form's, a profile whose section is unusable does not load, and a large model builds in
//! bounded time.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::collections::BTreeMap;
use std::path::PathBuf;

use kyubi_clr::Error;
use kyubi_clr::output::{
    Cell, Formats, TemplateModel, TemplateOutcome, TemplatePoint, TemplatePoints, TemplateRefused,
};
use kyubi_clr::writer::Writer;
use kyubi_context_contract::context_rows::{Definition, Snapshot, Thing};
use kyubi_core::{Chain, Envelope, LogId, PayloadEncoding, Record};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The shipped formats with the Sparkplug language and codec injected, as the output's
/// composition root does.
fn formats() -> Formats {
    let language =
        std::fs::read_to_string(root().join("context/languages/sparkplug-b.json")).unwrap();
    kyubi_clr::writer::shipped_formats()
        .unwrap()
        .with_language("sparkplug-b", &language)
        .with_metric_datatypes(
            kyubi_sparkplug::DataType::value_kinds(),
            kyubi_sparkplug::DataType::property_kinds(),
        )
        .with_metric_codes(kyubi_sparkplug::DataType::codes())
}

fn profile_text() -> String {
    std::fs::read_to_string(root().join("context/formats/sparkplug-b.toml")).unwrap()
}

fn log() -> LogId {
    kyubi_core::testing::sample_log()
}

fn writer() -> Writer {
    let mut writer = Writer::shipped_with("sparkplug-b@3", &formats()).unwrap();
    writer.open(log());
    writer
}

/// One point: its thing, the thing's kind, the measure and the encoding.
struct Pt {
    thing: String,
    kind: Option<String>,
    measure: Option<String>,
    encoding: PayloadEncoding,
}

fn pt(thing: &str, kind: &str, measure: &str, encoding: PayloadEncoding) -> Pt {
    Pt {
        thing: thing.into(),
        kind: (!kind.is_empty()).then(|| kind.into()),
        measure: Some(measure.into()),
        encoding,
    }
}

fn id(p: &Pt, n: usize) -> String {
    format!("plc/{}.{n}", p.thing)
}

/// The context set the shipped pack's names give: one thing per equipment with its kind, one
/// point per channel with its owner and measure.
fn snapshot(points: &[Pt]) -> Snapshot {
    let mut snap = Snapshot::new("v1".into(), 1000);
    snap.schema.insert(
        "asset".into(),
        Definition {
            attributes: BTreeMap::from([("kind".into(), "text".into())]),
            ..Default::default()
        },
    );
    snap.schema.insert(
        "point".into(),
        Definition {
            attributes: BTreeMap::from([
                ("asset".into(), "text".into()),
                ("measure".into(), "text".into()),
            ]),
            references: BTreeMap::from([("asset".into(), "asset".into())]),
            ..Default::default()
        },
    );
    let mut things = BTreeMap::new();
    for (n, p) in points.iter().enumerate() {
        things.insert(
            p.thing.clone(),
            Thing {
                entity: "asset".into(),
                id: format!("thing:{}", p.thing),
                fields: BTreeMap::from([("kind".into(), p.kind.clone())]),
            },
        );
        snap.things.push(Thing {
            entity: "point".into(),
            id: id(p, n),
            fields: BTreeMap::from([
                ("asset".into(), Some(format!("thing:{}", p.thing))),
                ("measure".into(), p.measure.clone()),
            ]),
        });
    }
    snap.things.extend(things.into_values());
    snap
}

fn sealed(snapshot: &Snapshot) -> Envelope {
    Chain::new(log())
        .append(Record::of(snapshot).unwrap())
        .unwrap()
}

fn points(site: &[Pt], facts: impl Fn(usize) -> BTreeMap<String, String>) -> TemplatePoints {
    TemplatePoints {
        points: site
            .iter()
            .enumerate()
            .map(|(n, p)| TemplatePoint {
                id: id(p, n),
                device: format!("gis-{}", p.thing),
                alias: u64::try_from(n).unwrap() + 1,
                encoding: p.encoding,
                unit: None,
                facts: facts(n),
            })
            .collect(),
        mapping_version: Some(4),
        identified: true,
    }
}

fn outcome(site: &[Pt], facts: impl Fn(usize) -> BTreeMap<String, String>) -> TemplateOutcome {
    let batch = writer()
        .templates(&[sealed(&snapshot(site))], &points(site, facts))
        .unwrap();
    assert_eq!(batch.refused, None);
    assert_eq!(batch.items.len(), 1, "one model per context set");
    batch.items.into_iter().next().unwrap().1
}

fn none(_: usize) -> BTreeMap<String, String> {
    BTreeMap::new()
}

fn refusal(site: &[Pt]) -> TemplateRefused {
    outcome(site, none).unwrap_err()
}

#[test]
fn kinds_instances_and_engineering_properties_come_from_the_context_set_and_the_facts() {
    use PayloadEncoding::{Bool, F64Be, I16Be};
    let site = [
        pt("tk-1", "tank", "level", F64Be),
        pt("tk-1", "tank", "temp", I16Be),
        pt("tk-2", "tank", "level", F64Be),
        pt("p-1", "pump", "run", Bool),
        pt("x-1", "", "flow", F64Be),
    ];
    let facts = |n: usize| {
        let mut f = BTreeMap::from([
            ("unit_code".to_owned(), "m".to_owned()),
            ("unit_name".to_owned(), "metre".to_owned()),
            ("range_low".to_owned(), "0".to_owned()),
            (
                "range_high".to_owned(),
                if n == 2 { "6" } else { "5" }.to_owned(),
            ),
            ("meaning".to_owned(), "Level".to_owned()),
            ("not_a_fact".to_owned(), "ignored".to_owned()),
        ]);
        if n == 1 {
            f.insert("range_low".into(), "NaN".into());
        }
        f
    };
    let model: TemplateModel = outcome(&site, facts).unwrap();
    assert_eq!(model.kinds().keys().collect::<Vec<_>>(), ["pump", "tank"]);
    let tank = &model.kinds()["tank"];
    assert_eq!(tank.definition(), "_types_/tank");
    assert_eq!(tank.version().len(), 16, "an 8-byte digest in hex");
    let level = &tank.members()["level"];
    assert_eq!(level.datatype(), "Double");
    assert_eq!(tank.members()["temp"].datatype(), "Int16");
    // Only what every tank agrees on: the high limit differs, so the definition has none.
    let names: Vec<_> = level.properties().iter().map(|p| p.name()).collect();
    assert_eq!(names, ["engUnit", "engLow", "Documentation"]);
    assert_eq!(
        level.properties()[0].value(),
        &Cell::Text("metre (m)".into())
    );
    assert_eq!(level.properties()[1].datatype(), "Double");
    // Each instance member keeps its own point's facts; a limit that is no number is left out.
    let (instance, own) = model.member(&id(&site[2], 2)).unwrap();
    assert_eq!((instance.kind(), instance.name()), ("tank", "tank"));
    assert_eq!(instance.version(), tank.version());
    assert!(
        own.properties()
            .iter()
            .any(|p| p.name() == "engHigh" && p.value() == &Cell::F64(6.0))
    );
    let (_, temp) = model.member(&id(&site[1], 1)).unwrap();
    assert!(!temp.properties().iter().any(|p| p.name() == "engLow"));
    // Instances follow every point's alias, in device order; a thing with no kind stays flat.
    let aliases: Vec<_> = model
        .instances()
        .iter()
        .map(|(d, i)| (d.as_str(), i.alias()))
        .collect();
    assert_eq!(aliases, [("gis-p-1", 6), ("gis-tk-1", 7), ("gis-tk-2", 8)]);
    assert!(model.member(&id(&site[4], 4)).is_none());
    // Every point, flat or not, has its birth metric with no record yet.
    let unborn = model.unrecorded(&id(&site[4], 4)).unwrap();
    assert!(unborn.is_null());
    assert_eq!(unborn.datatype(), Some("Double"));
    let props: Vec<_> = unborn
        .properties()
        .iter()
        .map(|p| (p.name(), p.datatype(), p.value().clone()))
        .collect();
    assert_eq!(
        props,
        [
            ("Quality", "Int32", Cell::I32(0)),
            (
                "unit",
                "String",
                Cell::Null(kyubi_clr::output::ColumnType::Text)
            ),
            ("mappingVersion", "UInt32", Cell::U32(4)),
            ("pointId", "String", Cell::Text(id(&site[4], 4))),
        ]
    );
}

#[test]
fn a_changed_role_is_a_new_definition_version() {
    let site = [pt("tk-1", "tank", "level", PayloadEncoding::F64Be)];
    let with = |role: &'static str| {
        move |_: usize| BTreeMap::from([("semantic_role".to_owned(), role.to_owned())])
    };
    let measured = outcome(&site, with("measure")).unwrap();
    let setpoint = outcome(&site, with("setpoint")).unwrap();
    assert_ne!(
        measured.kinds()["tank"].version(),
        setpoint.kinds()["tank"].version()
    );
    assert_eq!(
        measured.kinds()["tank"].members()["level"].properties()[0].name(),
        "semanticRole"
    );
}

#[test]
fn hostile_kind_and_member_names_are_refused_with_the_cause() {
    let long = "k".repeat(129);
    for (kind, measure, cause) in [
        ("a/b", "level", "'/'"),
        ("tank+", "level", "'+'"),
        ("#", "level", "'#'"),
        ("ta\0nk", "level", "control"),
        ("tank", "spBv1.0/#", "'/'"),
        ("tank", "a\nb", "control"),
        (long.as_str(), "level", "name limit"),
        ("tank", long.as_str(), "name limit"),
        ("---", "level", "folded"),
    ] {
        let err = refusal(&[pt("tk-1", kind, measure, PayloadEncoding::F64Be)]);
        let text = err.to_string();
        assert!(matches!(err, TemplateRefused::Name { .. }), "{text}");
        assert!(text.contains(cause), "{kind:?}/{measure:?}: {text}");
        assert!(text.len() < 300, "the name is cut in the message");
    }
}

#[test]
fn too_many_members_two_kinds_two_members_and_two_datatypes_are_refused() {
    use PayloadEncoding::{F64Be, U16Be};
    let many: Vec<_> = (0..1001)
        .map(|i| pt("tk-1", "tank", &format!("m{i}"), F64Be))
        .collect();
    assert!(matches!(
        refusal(&many),
        TemplateRefused::TooManyMembers { ref kind, members: 1001, limit: 1000 } if kind == "tank"
    ));
    // Two things on one device of two kinds: the device is one instance.
    let mut a = pt("tk-1", "tank", "level", F64Be);
    let b = Pt {
        thing: "tk-1b".into(),
        ..pt("tk-1", "pump", "run", F64Be)
    };
    let mut site = vec![a, b];
    let pts = TemplatePoints {
        points: site
            .iter()
            .enumerate()
            .map(|(n, p)| TemplatePoint {
                id: id(p, n),
                device: "gis-tk-1".into(),
                alias: u64::try_from(n).unwrap() + 1,
                encoding: p.encoding,
                unit: None,
                facts: BTreeMap::new(),
            })
            .collect(),
        ..TemplatePoints::default()
    };
    let batch = writer()
        .templates(&[sealed(&snapshot(&site))], &pts)
        .unwrap();
    assert_eq!(
        batch.items[0].1.clone().unwrap_err().to_string(),
        r#"Sparkplug device gis-tk-1 has things of two kinds, "tank" and "pump""#
    );
    a = pt("tk-1", "tank", "level", F64Be);
    site = vec![a, pt("tk-1", "tank", "level", F64Be)];
    assert_eq!(
        refusal(&site).to_string(),
        r#"Sparkplug device gis-tk-1 has two points measuring "level""#
    );
    let conflict = [
        pt("tk-1", "tank", "level", F64Be),
        pt("tk-2", "tank", "level", U16Be),
    ];
    assert_eq!(
        refusal(&conflict).to_string(),
        r#"Sparkplug kind "tank" member "level" has two datatypes"#
    );
}

#[test]
fn a_record_that_is_no_context_set_gives_no_model_and_a_format_without_templates_is_refused() {
    let site = [pt("tk-1", "tank", "level", PayloadEncoding::F64Be)];
    let reading = Chain::new(log())
        .append(kyubi_context_contract::testing::reading(1500, 7, true))
        .unwrap();
    let batch = writer()
        .templates(&[reading], &points(&site, none))
        .unwrap();
    assert!(batch.items.is_empty() && batch.refused.is_none());
    // Before any context set: only each point's birth metric with no record yet.
    let bare = writer().unrecorded(&points(&site, none)).unwrap().unwrap();
    assert!(bare.kinds().is_empty() && bare.instances().is_empty());
    assert!(bare.unrecorded(&id(&site[0], 0)).is_some());
    let mut json = Writer::shipped("readable-json@2").unwrap();
    json.open(log());
    assert!(matches!(
        json.unrecorded(&points(&site, none)),
        Err(Error::Document("the format writes no templates"))
    ));
}

#[test]
fn a_profile_whose_templates_section_is_unusable_does_not_load() {
    let text = profile_text();
    assert!(formats().load(text.as_bytes()).is_ok());
    let refused = |text: &str, why: &str| match formats().load(text.as_bytes()) {
        Err(Error::Document(m)) if m == why => {}
        other => panic!("expected {why:?}, got {other:?}"),
    };
    refused(
        &text.replace("max_members = 1000", "max_members = 0"),
        "template limits must be above zero",
    );
    refused(
        &text.replace("max_name_bytes = 128", "max_name_bytes = 0"),
        "template limits must be above zero",
    );
    refused(
        &text.replace("thing = \"asset\"", "thing = \"\""),
        "a template name must be nonempty and single-line",
    );
    refused(
        &text.replace("measure = \"measure\"", "measure = \"a\\nb\""),
        "a template name must be nonempty and single-line",
    );
    refused(
        &text.replace("engLow", "engUnit"),
        "template property names must be distinct",
    );
    refused(
        &text.replace("point_identity = \"pointId\"", "point_identity = \"unit\""),
        "template property names must be distinct",
    );
    refused(
        &text.replace(
            "definition_prefix = \"_types_/\"",
            "definition_prefix = \"_types_/#\"",
        ),
        "a template definition prefix must be a literal name",
    );
    refused(
        &text.replace("u32 = \"UInt32\"\n", ""),
        "a template property carries a kind the format or the codec's properties do not",
    );
    // An unknown key is no section at all.
    assert!(
        formats()
            .load(
                text.replace("[templates.model]", "[templates.model]\ncolour = \"red\"")
                    .as_bytes()
            )
            .is_err()
    );
    // Without the codec's codes a definition's version cannot be written.
    let language =
        std::fs::read_to_string(root().join("context/languages/sparkplug-b.json")).unwrap();
    let no_codes = kyubi_clr::writer::shipped_formats()
        .unwrap()
        .with_language("sparkplug-b", &language)
        .with_metric_datatypes(
            kyubi_sparkplug::DataType::value_kinds(),
            kyubi_sparkplug::DataType::property_kinds(),
        );
    assert!(matches!(
        no_codes.load(text.as_bytes()),
        Err(Error::Document(
            "a template datatype has no code in the codec"
        ))
    ));
    // Only a metrics profile writes templates.
    let json = std::fs::read_to_string(root().join("context/formats/readable-json.toml")).unwrap();
    let start = text.find("\n[templates]\n").unwrap();
    let section = &text[start..text.find("[[field]]").unwrap()];
    let first_field = json.find("[[field]]").unwrap();
    let with_templates = format!("{}{section}{}", &json[..first_field], &json[first_field..]);
    assert!(formats().load(with_templates.as_bytes()).is_err());
}

/// 20,000 points over 500 things of 20 kinds: the model builds within bounds (a few seconds in
/// a debug build, linear in the points), and every point has its birth metric.
#[test]
fn a_twenty_thousand_point_model_builds_within_bounds() {
    let mut site = Vec::with_capacity(20_000);
    for k in 0..20 {
        for t in 0..25 {
            for m in 0..40 {
                site.push(pt(
                    &format!("k{k}-t{t}"),
                    &format!("kind{k}"),
                    &format!("m{m}"),
                    if m % 2 == 0 {
                        PayloadEncoding::F64Be
                    } else {
                        PayloadEncoding::I32Be
                    },
                ));
            }
        }
    }
    let facts = |_: usize| BTreeMap::from([("unit_code".to_owned(), "Cel".to_owned())]);
    let envelope = sealed(&snapshot(&site));
    let pts = points(&site, facts);
    let started = std::time::Instant::now();
    let batch = writer().templates(&[envelope], &pts).unwrap();
    let took = started.elapsed();
    let model = batch.items.into_iter().next().unwrap().1.unwrap();
    assert_eq!(model.kinds().len(), 20);
    assert_eq!(model.instances().len(), 500);
    assert!(model.kinds().values().all(|k| k.members().len() == 40));
    assert!((0..site.len()).all(|n| model.unrecorded(&id(&site[n], n)).is_some()));
    assert!(took < std::time::Duration::from_secs(30), "{took:?}");
}
