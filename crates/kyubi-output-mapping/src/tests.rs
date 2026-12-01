#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn setup() -> (Central, Settings, Library) {
    let central = Central::shipped().unwrap();
    let settings = Settings::shipped().unwrap();
    let library = Library::load(&root().join("context/edge"), &central, &settings).unwrap();
    (central, settings, library)
}

fn all_groups(central: &Central) -> BTreeSet<String> {
    central.groups().iter().map(|g| g.name.clone()).collect()
}

/// The outputs the feature covers, by connector folder, read from the cards: each card that
/// shows itself as an output and names a default edge schema must carry a `[target]`.
fn outputs() -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct Shown {
        direction: kyubi_engine_api::CardDirection,
        edge_schema: Option<String>,
    }
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(root().join("connectors")).unwrap() {
        let entry = entry.unwrap();
        let Ok(text) = std::fs::read_to_string(entry.path().join("card.toml")) else {
            continue;
        };
        let shown: Shown = toml::from_str(&text)
            .unwrap_or_else(|e| panic!("{}: card direction: {e}", entry.path().display()));
        if shown.edge_schema.is_some() && shown.direction.sends() {
            folders.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    folders.sort();
    assert!(!folders.is_empty(), "no output card names an edge schema");
    folders
}

fn card(folder: &str) -> String {
    std::fs::read_to_string(root().join("connectors").join(folder).join("card.toml")).unwrap()
}

#[test]
fn the_central_schema_and_every_shipped_edge_schema_read() {
    let (central, _, library) = setup();
    assert!(central.part("value").is_some() && central.has_group("has_part"));
    assert!(library.facing(Direction::Out).count() >= 7);
    assert!(
        library
            .facing(Direction::In)
            .any(|s| s.id == "sparkplug-paths")
    );
}

#[test]
fn every_card_in_the_repository_reads_and_each_output_card_carries_a_target() {
    let (central, _, library) = setup();
    for entry in std::fs::read_dir(root().join("connectors")).unwrap() {
        let path = entry.unwrap().path().join("card.toml");
        if let Ok(text) = std::fs::read_to_string(&path) {
            Target::of_card(&text, &central, &library)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            Target::inbound_of_card(&text, &library)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        }
    }
    for folder in outputs() {
        let target = Target::of_card(&card(&folder), &central, &library).unwrap();
        assert!(target.is_some(), "{folder} has no [target]");
    }
    assert_eq!(
        Target::inbound_of_card(&card("native-mqtt-in"), &library)
            .unwrap()
            .as_deref(),
        Some("sparkplug-paths")
    );
}

/// Contract test per adapter card: its proposed contract checks, and its fit against a model
/// holding every group is what its card says it accepts.
#[test]
fn per_card_contract_proposal_checks_and_fits_as_the_card_says() {
    let (central, settings, library) = setup();
    let held = all_groups(&central);
    for folder in outputs() {
        let target = Target::of_card(&card(&folder), &central, &library)
            .unwrap()
            .unwrap();
        let schema = library.get(&target.edge_schema).unwrap();
        let proposal = Contract::propose(&folder, schema, &central, None);
        let reviewed = Contract::review(None, proposal, schema, &central, &settings).unwrap();
        let (contract, change) = Contract::apply(None, reviewed, "owner").unwrap();
        assert_eq!(contract.version, 1);
        assert_eq!(change.after, contract.digest());
        assert!(change.before.is_none());
        let fit = fit(&held, Some(&target), schema, &contract, &central);
        let expected_lost: BTreeSet<String> = held
            .iter()
            .filter(|g| !target.accepts.contains(*g))
            .cloned()
            .collect();
        if expected_lost.is_empty() {
            assert!(
                matches!(fit, Fit::TakesEverything { .. }),
                "{folder}: {fit:?}"
            );
        } else {
            assert_eq!(fit, Fit::Loses(expected_lost), "{folder}");
        }
    }
}

#[test]
fn fit_states_takes_loses_cant_take_and_unknown() {
    let (central, settings, library) = setup();
    let schema = library.get("uns-isa95").unwrap();
    let target = Target::of_card(&card("native-mqtt"), &central, &library).unwrap();
    let contract = Contract::propose("plant-mqtt", schema, &central, None);
    let held: BTreeSet<String> = ["tree", "reading"].map(String::from).into();
    assert!(matches!(
        fit(&held, target.as_ref(), schema, &contract, &central),
        Fit::TakesEverything { .. }
    ));
    let grown: BTreeSet<String> = ["tree", "reading", "has_part"].map(String::from).into();
    assert_eq!(
        fit(&grown, target.as_ref(), schema, &contract, &central),
        Fit::Loses(["has_part".to_string()].into())
    );
    // The signer accepted the loss: it is recorded in the contract and no longer reported.
    let mut accepted = contract.clone();
    accepted.losses.insert("has_part".into());
    accepted.check(schema, &central, &settings).unwrap();
    assert!(matches!(
        fit(&grown, target.as_ref(), schema, &accepted, &central),
        Fit::TakesEverything { .. }
    ));
    // A required field unmapped: can't take it.
    let mut no_time = contract.clone();
    no_time.line.retain(|l| l.field != "payload.time");
    assert_eq!(
        fit(&held, target.as_ref(), schema, &no_time, &central),
        Fit::CantTake("needs payload.time; none mapped".into())
    );
    // A card with no [target]: fit unknown, never "takes everything".
    assert_eq!(fit(&held, None, schema, &contract, &central), Fit::Unknown);
}

#[test]
fn review_shows_the_changed_line_and_a_stale_review_is_refused() {
    let (central, settings, library) = setup();
    let schema = library.get("sql-context").unwrap();
    let first = Contract::review(
        None,
        Contract::propose("test-db", schema, &central, None),
        schema,
        &central,
        &settings,
    )
    .unwrap();
    let (v1, _) = Contract::apply(None, first, "owner").unwrap();
    let mut next = v1.clone();
    for l in &mut next.line {
        if l.field == "current.value" {
            l.part = "@reading.value".into();
            l.by = "owner".into();
        }
    }
    let reviewed = Contract::review(Some(&v1), next, schema, &central, &settings).unwrap();
    assert_eq!(reviewed.changed.len(), 1);
    assert_eq!(reviewed.removed.len(), 1);
    assert_eq!(reviewed.contract.version, 2);
    // Another change applied first: this review is stale.
    let mut moved = v1.clone();
    moved.version = 2;
    assert!(Contract::apply(Some(&moved), reviewed.clone(), "owner").is_err());
    let (v2, change) = Contract::apply(Some(&v1), reviewed, "owner").unwrap();
    assert_eq!(change.before, Some(v1.digest()));
    assert_ne!(v1.digest(), v2.digest());
    assert_eq!(v2.cite(), "test-db@2");
}

#[test]
fn hostile_mappings_are_refused_whole() {
    let (central, settings, library) = setup();
    let schema = library.get("sql-context").unwrap();
    let good = Contract::propose("test-db", schema, &central, None);
    let refuse = |c: Contract| {
        Contract::review(None, c, schema, &central, &settings)
            .unwrap_err()
            .0
    };
    // Huge: more lines than max_lines.
    let mut huge = good.clone();
    huge.line = (0..=settings.max_lines)
        .map(|i| Line {
            part: "value".into(),
            field: format!("x{i}"),
            by: "x".into(),
        })
        .collect();
    assert!(refuse(huge).contains("max_lines"));
    // A copy chain that loops.
    let mut looping = good.clone();
    for l in &mut looping.line {
        if l.field == "reading.value" {
            l.part = "@current.value".into();
        }
        if l.field == "current.value" {
            l.part = "@reading.value".into();
        }
    }
    assert!(refuse(looping).contains("loops"));
    // Unknown part, unknown field, a field twice, a wrong type, another schema.
    let with = |part: &str, field: &str| {
        let mut c = good.clone();
        c.line.push(Line {
            part: part.into(),
            field: field.into(),
            by: "x".into(),
        });
        c
    };
    assert!(refuse(with("weather", "reading.signal")).contains("twice"));
    let mut unknown = good.clone();
    unknown.line[0].part = "weather".into();
    assert!(refuse(unknown).contains("not a central part"));
    assert!(refuse(with("value", "no.such")).contains("not a field"));
    let mut wrong = good.clone();
    for l in &mut wrong.line {
        if l.field == "reading.time" {
            l.part = "unit".into();
        }
    }
    assert!(refuse(wrong).contains("reading.time is time but unit is text"));
    let mut other = good.clone();
    other.base = "sql-context@1".into();
    assert!(refuse(other).contains("made for"));
}

#[test]
fn hostile_packs_and_descriptions_are_refused() {
    let (central, settings, library) = setup();
    let bad = |text: &str| EdgeSchema::parse(text, &central, &settings).unwrap_err().0;
    let head =
        "id = \"x\"\nversion = 1\ntitle = \"x\"\ndirections = [\"out\"]\nstyle = \"topic\"\n";
    assert!(
        bad(&format!("{head}template = \"{{site}}/{{weather}}\"\n")).contains("not a central part")
    );
    assert!(bad(&format!("{head}template = \"{{site\"\n")).contains("without"));
    assert!(
        bad(&format!("{head}[[field]]\nname = \"a\"\ntype = \"blob\"\n")).contains("unknown type")
    );
    assert!(bad(&"#".repeat(settings.max_bytes + 1)).contains("max_bytes"));
    let schema = library.get("webhook-json").unwrap();
    let mut deep = String::new();
    for _ in 0..64 {
        deep.push_str("{\"type\":\"object\",\"properties\":{\"a\":");
    }
    deep.push_str("{\"type\":\"number\"}");
    for _ in 0..64 {
        deep.push_str("}}");
    }
    // A deep but bounded schema reads; one that is too large is refused.
    let tight = Settings {
        max_fields: 8,
        ..settings.clone()
    };
    assert!(Description::from_json_schema(&deep, schema, &tight).is_err());
    assert!(
        Description::from_json_schema(&"x".repeat(settings.max_bytes + 1), schema, &settings)
            .is_err()
    );
}

#[test]
fn sql_discovery_proposes_from_both_sides_and_drift_pauses_on_a_dropped_or_changed_column() {
    let (central, settings, library) = setup();
    let schema = library.get("sql-context").unwrap();
    let rows = schema.field.iter().map(|f| {
        let (table, column) = f.name.split_once('.').unwrap();
        // The target as it describes itself: each field's described type.
        let native = match f.described() {
            "number" => "double precision",
            "time" => "timestamp with time zone",
            "ref" => "reference",
            "integer" => "bigint",
            "flag" => "boolean",
            _ => "text",
        };
        (table, column, native)
    });
    let mut described =
        Description::from_columns(rows.collect::<Vec<_>>(), schema, &settings).unwrap();
    described.fields.insert(
        "reading.unit_extra".into(),
        FieldDesc {
            native: "text".into(),
            kind: Some("text".into()),
        },
    );
    let contract = Contract::propose("test-db", schema, &central, Some(&described));
    let expected = |f: &str| schema.field(f).map(|x| x.described().to_owned());
    assert!(drift(&contract, &described, expected).is_empty());
    // A column dropped on the target.
    let mut dropped = described.clone();
    dropped.fields.remove("machine.parent_id");
    let breaks = drift(&contract, &dropped, expected);
    assert_eq!(breaks, vec![Break::Gone("machine.parent_id".into())]);
    assert_eq!(
        breaks[0].to_string(),
        "contract broken: `machine.parent_id` is gone"
    );
    // A type changed on the target.
    let mut changed = described.clone();
    changed.fields.insert(
        "reading.value".into(),
        FieldDesc {
            native: "text".into(),
            kind: Some("text".into()),
        },
    );
    assert!(
        matches!(&drift(&contract, &changed, expected)[..], [Break::TypeChanged { field, .. }] if field == "reading.value")
    );
}

/// Only the broken output pauses; its batches wait in order behind the break and resume from
/// its bookmark once a fixed contract is signed. The other output keeps delivering.
#[test]
fn a_broken_contract_pauses_only_its_output_which_resumes_in_order_from_its_bookmark() {
    let (central, settings, library) = setup();
    let schema = library.get("sql-context").unwrap();
    let expected = |f: &str| schema.field(f).map(|x| x.described().to_owned());
    let full = Description::from_columns(
        schema
            .field
            .iter()
            .map(|f| {
                let (t, c) = f.name.split_once('.').unwrap();
                (
                    t,
                    c,
                    match f.described() {
                        "number" => "double precision",
                        "time" => "timestamp with time zone",
                        "ref" => "reference",
                        "integer" => "bigint",
                        "flag" => "boolean",
                        _ => "text",
                    },
                )
            })
            .collect::<Vec<_>>(),
        schema,
        &settings,
    )
    .unwrap();
    let contract = |name: &str| {
        Contract::apply(
            None,
            Contract::review(
                None,
                Contract::propose(name, schema, &central, None),
                schema,
                &central,
                &settings,
            )
            .unwrap(),
            "owner",
        )
        .unwrap()
        .0
    };
    let log: Vec<u64> = (1..=6).collect();
    let mut a = (
        Gate::new(contract("a"), settings.describe_every_ms),
        0usize,
        Vec::new(),
    );
    let mut b = (
        Gate::new(contract("b"), settings.describe_every_ms),
        0usize,
        Vec::new(),
    );
    let mut broken = full.clone();
    broken.fields.remove("reading.time");
    a.0.described(broken, 0);
    b.0.described(full.clone(), 0);
    for (gate, bookmark, sent) in [&mut a, &mut b] {
        while *bookmark < log.len() {
            match gate.next(expected) {
                Next::Deliver(cite) => {
                    sent.push((log[*bookmark], cite));
                    *bookmark += 1;
                }
                Next::Pause(_) => break,
            }
        }
    }
    assert!(
        a.2.is_empty() && a.1 == 0,
        "the broken output sent nothing and kept its bookmark"
    );
    assert_eq!(b.2.len(), 6, "the other output delivered everything");
    // The owner restores the column and signs again: a resumes from its bookmark, in order.
    a.0.signed(contract("a"));
    assert!(
        matches!(a.0.next(expected), Next::Pause(ref v) if v.is_empty()),
        "no unchecked shape is sent"
    );
    a.0.described(full, 1);
    while a.1 < log.len() {
        let Next::Deliver(cite) = a.0.next(expected) else {
            panic!("still paused")
        };
        a.2.push((log[a.1], cite));
        a.1 += 1;
    }
    assert_eq!(a.2.iter().map(|(p, _)| *p).collect::<Vec<_>>(), log);
    assert!(a.2.iter().all(|(_, c)| c == "a@1"));
    // The description is read again after describe_every_ms, and after any refusal.
    assert!(!a.0.needs_description(1));
    assert!(a.0.needs_description(1 + settings.describe_every_ms));
    a.0.refused();
    assert!(a.0.needs_description(2));
}

/// A fake CMDBuild REST v3 server: serves classes, attributes and domains, then drops a class.
#[test]
fn openmaint_profile_proposes_from_a_fake_cmdbuild_server_and_pauses_when_a_class_is_removed() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    let (central, settings, library) = setup();
    let schema = library.get("openmaint-cmdbuild").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let removed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let gone = removed.clone();
    let server = std::thread::spawn(move || {
        for stream in listener.incoming().take(10) {
            let mut stream = stream.unwrap();
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            // The whole request head, so closing never leaves unread bytes (a reset).
            while !request.ends_with(b"\r\n\r\n") {
                if stream.read(&mut byte).unwrap() == 0 {
                    break;
                }
                request.push(byte[0]);
            }
            let request = String::from_utf8_lossy(&request);
            let path = request.split_whitespace().nth(1).unwrap_or("/");
            let equipment = !gone.load(std::sync::atomic::Ordering::SeqCst);
            let body = match path {
                "/services/rest/v3/classes" => {
                    let mut ids = vec!["\"Site\"", "\"Building\""];
                    if equipment {
                        ids.push("\"Equipment\"");
                    }
                    format!("{{\"data\":[{}]}}", ids.iter().map(|i| format!("{{\"_id\":{i}}}")).collect::<Vec<_>>().join(","))
                }
                "/services/rest/v3/classes/Site/attributes" => r#"{"data":[{"name":"Code","type":"string"}]}"#.into(),
                "/services/rest/v3/classes/Building/attributes" => r#"{"data":[{"name":"Code","type":"string"}]}"#.into(),
                "/services/rest/v3/classes/Equipment/attributes" => r#"{"data":[{"name":"Code","type":"string"},{"name":"Type","type":"string"},{"name":"LastValue","type":"double"},{"name":"LastValueTime","type":"datetime"}]}"#.into(),
                "/services/rest/v3/domains" => r#"{"data":[{"_id":"BuildingEquipment"}]}"#.into(),
                _ => r#"{"data":[]}"#.into(),
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let get = |path: &str| -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out.split_once("\r\n\r\n").unwrap().1.to_string()
    };
    let describe = |get: &dyn Fn(&str) -> String| {
        let classes = get("/services/rest/v3/classes");
        let mut attributes = BTreeMap::new();
        for class in ["Site", "Building", "Equipment"] {
            attributes.insert(
                class.to_string(),
                get(&format!("/services/rest/v3/classes/{class}/attributes")),
            );
        }
        Description::from_catalog(
            &classes,
            &attributes,
            &get("/services/rest/v3/domains"),
            schema,
            &settings,
        )
        .unwrap()
    };
    let described = describe(&get);
    assert_eq!(
        described.fields["Equipment.LastValue"].kind.as_deref(),
        Some("number")
    );
    let contract = Contract::propose("cmms", schema, &central, Some(&described));
    let expected = |f: &str| schema.field(f).map(|x| x.described().to_owned());
    assert!(
        drift(&contract, &described, expected).is_empty(),
        "every proposed line is on the server"
    );
    removed.store(true, std::sync::atomic::Ordering::SeqCst);
    let after = describe(&get);
    let breaks = drift(&contract, &after, expected);
    assert!(
        breaks
            .iter()
            .any(|b| b.to_string() == "contract broken: `Equipment.Code` is gone"),
        "{breaks:?}"
    );
    drop(server);
}

#[test]
fn json_schema_discovery_reads_nested_properties() {
    let (_, settings, library) = setup();
    let schema = library.get("kafka-json").unwrap();
    let described = Description::from_json_schema(
        r#"{"type":"object","properties":{"value":{"type":"number"},"meta":{"type":"object","properties":{"unit":{"type":"string"}}}}}"#,
        schema,
        &settings,
    )
    .unwrap();
    assert_eq!(described.fields["value"].kind.as_deref(), Some("number"));
    assert_eq!(described.fields["meta.unit"].kind.as_deref(), Some("text"));
}

#[test]
fn what_arrived_defaults_to_its_setting_pages_and_refuses_past_the_hard_bound() {
    let settings = Settings::shipped().unwrap();
    assert_eq!(settings.arrived.default, 50);
    let mut arrived = Arrived::new(&settings);
    for i in 0..(settings.arrived.max + 20) {
        arrived.sent(i);
    }
    let first = arrived.page(0, None, &settings).unwrap();
    assert_eq!(first.items.len(), 50);
    assert_eq!(first.total, settings.arrived.max, "kept to the hard bound");
    assert_eq!(first.items[0], settings.arrived.max + 19, "newest first");
    assert_eq!(first.next, Some(50));
    assert!(
        arrived
            .page(0, Some(settings.arrived.max + 1), &settings)
            .is_err()
    );
    assert!(arrived.page(0, Some(0), &settings).is_err());
    let last = arrived
        .page(settings.arrived.max - 5, Some(50), &settings)
        .unwrap();
    assert_eq!((last.items.len(), last.next), (5, None));
    // The shipped file with only its default above its hard bound: refused by that check, not
    // by a setting the text lacks (every other one, `json_depth` included, is there).
    let shipped = std::fs::read_to_string(root().join("config/output-mapping.toml")).unwrap();
    assert!(Settings::parse(&shipped).is_ok());
    let over = shipped.replacen("\ndefault = 50", "\ndefault = 501", 1);
    assert_ne!(over, shipped, "the shipped default moved: update this case");
    let refused = Settings::parse(&over).unwrap_err().0;
    assert!(
        refused.contains("more by default than its hard bound"),
        "{refused}"
    );
}

#[test]
fn export_is_schema_only_and_refuses_site_words() {
    let (central, settings, _) = setup();
    let text = std::fs::read_to_string(root().join("context/edge/uns-isa95.toml")).unwrap();
    let words: BTreeSet<String> = ["Porto Plant", "P-101", "1482"].map(String::from).into();
    let exported = export(&text, &words, &central, &settings).unwrap();
    assert!(exported.review.iter().any(|l| l.starts_with("template:")));
    let leaky = text.replace("{site}/{area}", "Porto Plant/{area}");
    let refused = export(&leaky, &words, &central, &settings).unwrap_err().0;
    assert!(refused.contains("Porto Plant") && refused.contains("schemas only"));
}

#[test]
fn a_card_direction_that_is_missing_or_unknown_is_not_read() {
    use kyubi_engine_api::CardDirection;
    #[derive(Debug, serde::Deserialize)]
    struct Shown {
        direction: CardDirection,
    }
    assert_eq!(
        toml::from_str::<Shown>("direction = \"both\"")
            .unwrap()
            .direction,
        CardDirection::Both
    );
    for text in ["", "direction = \"sideways\"", "direction = 1"] {
        assert!(toml::from_str::<Shown>(text).is_err(), "{text:?}");
    }
}
