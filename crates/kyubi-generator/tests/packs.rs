//! The shipped packs on a demo site: golden output, the same set for the same model, hostile
//! model values kept inert in every format, the sealed set's round trip, and every refusal.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_generator::views::{Field, Schema, Signal, Site, Views};
use kyubi_generator::{GeneratedSet, Limits, Pack};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn limits() -> Limits {
    Limits::parse(&std::fs::read_to_string(root().join("generate/limits.toml")).unwrap()).unwrap()
}
fn pack(name: &str) -> Pack {
    Pack::load(&root().join("generate/packs").join(name), limits()).unwrap()
}

fn signal(
    machine: &str,
    leaf: &str,
    address: &str,
    encoding: &str,
    unit: &str,
    range: Option<(f64, f64)>,
) -> Signal {
    Signal {
        name: if machine.is_empty() {
            address.into()
        } else {
            format!("{machine}/{leaf}")
        },
        machine: machine.into(),
        leaf: leaf.into(),
        publication_path: (!machine.is_empty()).then(|| format!("{machine}/{leaf}")),
        device: "opc-plc".into(),
        address: address.into(),
        encoding: (!encoding.is_empty()).then(|| encoding.into()),
        unit: (!unit.is_empty()).then(|| unit.into()),
        ucum: None,
        low: range.map(|r| r.0),
        high: range.map(|r| r.1),
        measure: None,
        measure_label: None,
        range: false,
        xid: String::new(),
        key: String::new(),
    }
}

/// The demo site: two machines on one line, one unnamed channel, two schema types.
fn demo() -> Views {
    let mut speed = signal(
        "press-shop/line-1/press-3",
        "speed",
        "ns=2;s=Press3.Speed",
        "f32be",
        "rpm",
        Some((0.0, 120.0)),
    );
    speed.ucum = Some("/min".into());
    speed.measure = Some("rotational speed".into());
    Views::new(
        Site {
            id: "press-shop".into(),
            name: "Press shop".into(),
        },
        vec![
            speed,
            signal(
                "press-shop/line-1/press-3",
                "running",
                "ns=2;s=Press3.Run",
                "bool",
                "",
                None,
            ),
            signal(
                "press-shop/line-1/oven-1",
                "temperature",
                "ns=2;s=Oven1.Temp",
                "i16be",
                "°C",
                Some((0.0, 300.0)),
            ),
            signal("", "", "ns=2;s=Spare.7", "u32be", "", None),
        ],
        vec![
            Schema {
                name: "machine".into(),
                fields: vec![
                    Field {
                        name: "line".into(),
                        kind: "line".into(),
                        reference: true,
                    },
                    Field {
                        name: "serial".into(),
                        kind: "text".into(),
                        reference: false,
                    },
                ],
            },
            Schema {
                name: "line".into(),
                fields: vec![Field {
                    name: "name".into(),
                    kind: "text".into(),
                    reference: false,
                }],
            },
        ],
    )
    .with_kinds(
        &[
            ("press-shop/line-1/oven-1".to_owned(), "vessel".to_owned()),
            ("press-shop/line-1/press-3".to_owned(), "press".to_owned()),
        ]
        .into(),
    )
    .with_relations(vec![
        (
            "press-shop/line-1/oven-1".into(),
            "press-shop/line-1/press-3".into(),
            "feeds".into(),
        ),
        // A relation to something that is not a machine is not drawn.
        (
            "press-shop/line-1/oven-1".into(),
            "elsewhere".into(),
            "feeds".into(),
        ),
    ])
}

const PACKS: [&str; 7] = [
    "tag-list",
    "site-handbook",
    "data-dictionary",
    "ignition-tags",
    "plant-graph",
    "dexpi-model",
    "fuxa-devices",
];

#[test]
fn each_shipped_pack_renders_its_golden_files_and_the_same_set_twice() {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    for name in PACKS {
        let pack = pack(name);
        let (set, files) = pack.generate(&demo(), 42, limits()).unwrap();
        let (again, _) = pack.generate(&demo(), 42, limits()).unwrap();
        assert!(set.same_files(&again), "{name}");
        assert_eq!(
            (set.pack.as_str(), set.position, set.site.as_str()),
            (name, 42, "press-shop")
        );
        for (path, bytes) in files {
            let expected = golden.join(name).join(&path);
            if std::env::var_os("KYUBI_WRITE_GOLDEN").is_some() {
                std::fs::create_dir_all(expected.parent().unwrap()).unwrap();
                std::fs::write(&expected, &bytes).unwrap();
            }
            assert_eq!(
                String::from_utf8(bytes).unwrap(),
                std::fs::read_to_string(&expected).unwrap_or_default(),
                "{name}/{path} changed; review it and rewrite with KYUBI_WRITE_GOLDEN=1"
            );
        }
    }
}

#[test]
fn the_ignition_export_is_one_folder_per_machine_with_typed_opc_tags() {
    let (_, files) = pack("ignition-tags")
        .generate(&demo(), 1, limits())
        .unwrap();
    let export: serde_json::Value = serde_json::from_slice(&files[0].1).unwrap();
    assert_eq!(export["tagType"], "Folder");
    let machines = export["tags"].as_array().unwrap();
    assert_eq!(machines.len(), 2);
    let press = machines
        .iter()
        .find(|m| m["name"] == "press-shop_line-1_press-3")
        .unwrap();
    let speed = press["tags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "speed")
        .unwrap();
    assert_eq!(speed["valueSource"], "opc");
    assert_eq!(speed["opcItemPath"], "ns=2;s=Press3.Speed");
    assert_eq!(speed["dataType"], "Float4");
    assert_eq!(
        (speed["engLow"].as_f64(), speed["engHigh"].as_f64()),
        (Some(0.0), Some(120.0))
    );
    let running = press["tags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "running")
        .unwrap();
    assert_eq!(running["dataType"], "Boolean");
    assert!(running.get("engLow").is_none() && running.get("engUnit").is_none());
    // The unnamed channel belongs to no machine: it is not exported as a tag.
    assert!(!String::from_utf8_lossy(&files[0].1).contains("Spare.7"));
}

#[test]
fn the_fuxa_import_is_one_device_per_source_with_typed_tags_keyed_by_id() {
    let (_, files) = pack("fuxa-devices").generate(&demo(), 1, limits()).unwrap();
    // FUXA's importDevices takes a JSON array of devices, each with an id and a name, and its
    // tags as an object keyed by tag id.
    let devices: serde_json::Value = serde_json::from_slice(&files[0].1).unwrap();
    let devices = devices.as_array().unwrap();
    assert_eq!(devices.len(), 1);
    let plc = &devices[0];
    assert_eq!(
        (plc["id"].as_str(), plc["name"].as_str()),
        (Some("d_press-shop_d1"), Some("opc-plc"))
    );
    assert_eq!(
        (
            plc["type"].as_str(),
            plc["enabled"].as_bool(),
            plc["polling"].as_u64()
        ),
        (Some("OPCUA"), Some(true), Some(1000))
    );
    let tags = plc["tags"].as_object().unwrap();
    for (key, tag) in tags {
        assert_eq!(tag["id"].as_str(), Some(key.as_str()));
        assert!(key.starts_with("t_press-shop_s"), "{key}");
    }
    let speed = tags
        .values()
        .find(|t| t["name"] == "press-shop/line-1/press-3/speed")
        .unwrap();
    assert_eq!(
        (speed["label"].as_str(), speed["type"].as_str()),
        (Some("speed"), Some("Float"))
    );
    assert_eq!(speed["address"], "ns=2;s=Press3.Speed");
    assert_eq!(speed["description"], "rpm");
    let running = tags.values().find(|t| t["label"] == "running").unwrap();
    assert_eq!(running["type"], "Boolean");
    // A channel not named yet is still on its device, under its address.
    assert!(
        tags.values()
            .any(|t| t["name"].as_str().is_some_and(|n| n.contains("Spare.7")))
    );
}

#[test]
fn hostile_model_values_stay_inert_in_every_format() {
    let hostile = "x\",\"evil\":1}\n=cmd|' /C calc'!A0 {{ site.id }} </t><x> | # *";
    let views = Views::new(
        Site {
            id: "site".into(),
            name: hostile.into(),
        },
        vec![signal(
            &format!("m/{}", hostile.replace('/', "_")),
            hostile,
            hostile,
            "f32be",
            hostile,
            None,
        )],
        vec![Schema {
            name: hostile.into(),
            fields: vec![Field {
                name: hostile.into(),
                kind: "text".into(),
                reference: false,
            }],
        }],
    );
    // A value a spreadsheet would run as a formula.
    let mut views = views;
    views.signals[0].unit = Some("=HYPERLINK(\"http://x\")".into());
    for name in PACKS {
        let (_, files) = pack(name).generate(&views, 1, limits()).unwrap();
        let text = String::from_utf8(files[0].1.clone()).unwrap();
        // The template's own placeholder in a value is never expanded.
        assert!(
            text.contains("{{ site.id }}") || name == "tag-list",
            "{name}"
        );
        match name {
            "ignition-tags" | "fuxa-devices" => {
                let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
                assert!(parsed.get("evil").is_none());
            }
            "plant-graph" | "dexpi-model" => {
                // XML stays well-formed: the value is text, never markup.
                assert!(!text.contains("</t><x>"), "{name}");
            }
            "tag-list" => {
                // The value's newline and commas stay inside its quoted field, and a formula at
                // the start of a field is made inert.
                assert!(text.contains("\"'=HYPERLINK("), "{text}");
                assert!(!text.contains(",=HYPERLINK") && !text.contains("\"=HYPERLINK"));
            }
            _ => {
                // Markdown: no raw table bar or heading from a value.
                for line in text.lines().filter(|l| l.starts_with('|')) {
                    assert!(!line.contains(" | # "), "{line}");
                }
            }
        }
    }
}

#[test]
fn a_sealed_set_reads_back_and_a_new_set_is_only_made_by_a_change() {
    let (set, _) = pack("tag-list").generate(&demo(), 7, limits()).unwrap();
    let record = kyubi_core::Record::of(&set).unwrap();
    let back = record.open::<GeneratedSet>().unwrap().unwrap();
    assert_eq!(back, set);
    let mut renamed = demo();
    renamed.signals[0].leaf = "spindle".into();
    let (changed, _) = pack("tag-list")
        .generate(
            &Views::new(renamed.site, renamed.signals, renamed.schemas),
            8,
            limits(),
        )
        .unwrap();
    assert!(!changed.same_files(&set));
    let (same, _) = pack("tag-list").generate(&demo(), 9, limits()).unwrap();
    assert!(same.same_files(&set));
}

fn write_pack(dir: &Path, pack_toml: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = dir.join("p");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("pack.toml"), pack_toml).unwrap();
    for (name, text) in files {
        std::fs::write(folder.join(name), text).unwrap();
    }
    folder
}

#[test]
fn packs_that_could_not_be_rendered_whole_or_would_leave_their_set_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let base = "name = \"p\"\nversion = \"1\"\nlicence = \"MIT\"\ndescription = \"d\"\n";
    let refused = |extra: &str, files: &[(&str, &str)]| {
        let folder = write_pack(dir.path(), &format!("{base}{extra}"), files);
        let said = Pack::load(&folder, limits())
            .map(|_| ())
            .unwrap_err()
            .to_string();
        std::fs::remove_dir_all(&folder).unwrap();
        said
    };
    let t = [("t.txt", "x")];
    assert!(
        refused(
            "[views]\nsignals = 2\n[[file]]\ntemplate = \"t.txt\"\nout = \"a.txt\"\n",
            &t
        )
        .contains("v1")
    );
    assert!(
        refused(
            "[views]\nplanets = 1\n[[file]]\ntemplate = \"t.txt\"\nout = \"a.txt\"\n",
            &t
        )
        .contains("does not have")
    );
    for out in [
        "../a.txt",
        "/etc/a",
        "a/../../b",
        ".hidden",
        "a\\\\b",
        "C:/x",
    ] {
        let said = refused(
            &format!("[views]\nsite = 1\n[[file]]\ntemplate = \"t.txt\"\nout = \"{out}\"\n"),
            &t,
        );
        assert!(said.contains("inside"), "{out}: {said}");
    }
    assert!(
        refused(
            "[views]\nsite = 1\n[[file]]\ntemplate = \"../t.txt\"\nout = \"a\"\n",
            &t
        )
        .contains("inside")
    );
    assert!(refused("[views]\nsite = 1\n[[file]]\ntemplate = \"t.txt\"\nout = \"a\"\n[[file]]\ntemplate = \"t.txt\"\nout = \"a\"\n", &t).contains("twice"));
    assert!(
        refused(
            "[views]\nsite = 1\n[[file]]\ntemplate = \"t.txt\"\nout = \"a\"\n",
            &[("t.txt", "{{#each x as y}}")]
        )
        .contains("not closed")
    );
    assert!(refused("[views]\nsite = 1\n[[map]]\nname = \"k\"\nview = \"signals\"\nfrom = \"x\"\ntable = {}\n[[file]]\ntemplate = \"t.txt\"\nout = \"a\"\n", &t).contains("does not read"));
    // A map with no word for a value, and no default: the set is not made.
    let folder = write_pack(
        dir.path(),
        &format!(
            "{base}[views]\nsignals = 1\n[[map]]\nname = \"k\"\nview = \"signals\"\nfrom = \"encoding\"\ntable = {{ f32be = \"F\" }}\n[[file]]\ntemplate = \"t.txt\"\nout = \"a\"\n"
        ),
        &[("t.txt", "{{#each signals as s}}{{ s.k }}{{/each}}")],
    );
    let said = Pack::load(&folder, limits())
        .unwrap()
        .generate(&demo(), 1, limits())
        .unwrap_err()
        .to_string();
    assert!(said.contains("no word"), "{said}");
    std::fs::remove_dir_all(&folder).unwrap();
    // Over the set's limit: nothing is made.
    let small = Limits {
        set_bytes: 10,
        ..limits()
    };
    assert!(
        pack("tag-list")
            .generate(&demo(), 1, small)
            .unwrap_err()
            .to_string()
            .contains("more than")
    );
    // More signals than the limit allows.
    let few = Limits {
        items: 2,
        ..limits()
    };
    assert!(pack("tag-list").generate(&demo(), 1, few).is_err());
}

#[test]
fn the_dexpi_export_reads_back_through_the_document_engine_as_the_same_plant() {
    let (_, files) = pack("dexpi-model").generate(&demo(), 1, limits()).unwrap();
    let settings = kyubi_documents::Settings::shipped().unwrap();
    let findings = kyubi_documents::dexpi::read(&files[0].1, &settings).unwrap();
    let of = |kind: &str| -> Vec<(String, String)> {
        let mut v: Vec<_> = findings
            .iter()
            .filter(|f| f.kind == kind)
            .map(|f| (f.subject.clone(), f.value.clone()))
            .collect();
        v.sort();
        v
    };
    assert_eq!(
        of("machine")
            .into_iter()
            .filter(|(_, class)| class != "ProcessInstrumentationFunction")
            .collect::<Vec<_>>(),
        vec![
            ("oven-1".to_owned(), "Vessel".to_owned()),
            ("press-3".to_owned(), "Equipment".to_owned())
        ]
    );
    assert_eq!(
        of("association"),
        vec![
            ("running".to_owned(), "press-3".to_owned()),
            ("speed".to_owned(), "press-3".to_owned()),
            ("temperature".to_owned(), "oven-1".to_owned())
        ]
    );
    assert_eq!(
        of("connection"),
        vec![("oven-1".to_owned(), "press-3".to_owned())]
    );
}

#[test]
fn the_plant_graph_is_laid_out_the_same_every_time_with_each_machine_once() {
    let views = demo();
    let grid = kyubi_generator::diagram::Grid {
        column: 220,
        row: 44,
        node_width: 180,
        node_height: 30,
        margin: 16,
        arrangement: kyubi_drawing::Arrangement::Row,
        label: 0,
        label_width: 0,
        sweeps: 0,
    };
    let one = kyubi_generator::diagram::layout(&views, grid);
    assert_eq!(one, kyubi_generator::diagram::layout(&demo(), grid));
    // Site, press-shop, line-1, two machines.
    assert_eq!(one.nodes.len(), 5);
    assert_eq!(one.nodes.iter().filter(|n| n.machine).count(), 2);
    // Four tree lines and the one relation.
    assert_eq!(one.edges.iter().filter(|e| !e.relation).count(), 4);
    assert_eq!(one.edges.iter().filter(|e| e.relation).count(), 1);
    // Nothing outside the picture.
    assert!(
        one.nodes
            .iter()
            .all(|n| n.x + n.w <= one.width && n.y + n.h <= one.height)
    );
    // A parent sits level with the middle of its children.
    let line = one
        .nodes
        .iter()
        .find(|n| n.path == "press-shop/line-1")
        .unwrap();
    let kids: Vec<_> = one
        .nodes
        .iter()
        .filter(|n| n.depth == line.depth + 1)
        .collect();
    assert_eq!(line.y, (kids[0].y + kids[1].y) / 2);
    let (_, files) = pack("plant-graph").generate(&views, 1, limits()).unwrap();
    let svg = String::from_utf8(files[0].1.clone()).unwrap();
    assert!(svg.starts_with("<svg ") && svg.trim_end().ends_with("</svg>"));
    assert_eq!(svg.matches("<rect ").count(), 5);
}

#[test]
fn an_ignition_export_reads_back_as_evidence_and_never_as_a_guess() {
    let ignition = pack("ignition-tags");
    let (_, files) = ignition.generate(&demo(), 1, limits()).unwrap();
    let evidence = ignition.import(&files[0].1, limits()).unwrap();
    let about = |subject: &str| -> Vec<(String, String)> {
        evidence
            .iter()
            .filter(|e| e.subject == subject)
            .map(|e| (e.kind.clone(), e.value.clone()))
            .collect()
    };
    let speed = about("press-shop_line-1_press-3/speed");
    for expected in [
        ("tag", "speed"),
        ("address", "ns=2;s=Press3.Speed"),
        ("unit", "rpm"),
        ("low", "0.0"),
        ("high", "120.0"),
        ("encoding", "f32be"),
    ] {
        assert!(
            speed.contains(&(expected.0.to_owned(), expected.1.to_owned())),
            "{expected:?} in {speed:?}"
        );
    }
    // Int2 stands for both i16be and u8: no encoding evidence rather than a guess.
    let temperature = about("press-shop_line-1_oven-1/temperature");
    assert!(
        temperature.iter().all(|(kind, _)| kind != "encoding"),
        "{temperature:?}"
    );
    assert!(evidence.iter().all(|e| e.place.starts_with("/tags/")));
    // Hostile or broken exports are refused, never half read.
    for bad in [
        &b"not json"[..],
        br#"{"name":"s","tagType":"Folder","tags":[{"tagType":"AtomicTag"}]}"#,
        br#"{"name":"s","tagType":"Folder","tags":[{"name":"a/b","tagType":"AtomicTag"}]}"#,
        br#"{"name":"s","tagType":"Folder","tags":"x"}"#,
        br#"{"name":"s","tagType":"Folder","tags":[7]}"#,
    ] {
        assert!(
            ignition.import(bad, limits()).is_err(),
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
    let deep = (0..40).fold(
        r#"{"name":"t","tagType":"AtomicTag"}"#.to_owned(),
        |inner, i| format!(r#"{{"name":"f{i}","tagType":"Folder","tags":[{inner}]}}"#),
    );
    assert!(
        ignition
            .import(deep.as_bytes(), limits())
            .unwrap_err()
            .to_string()
            .contains("deeper")
    );
    let many = Limits {
        import_items: 3,
        ..limits()
    };
    assert!(
        ignition
            .import(&files[0].1, many)
            .unwrap_err()
            .to_string()
            .contains("more than")
    );
    // A pack that reads nothing back says so.
    assert!(pack("tag-list").import(b"{}", limits()).is_err());
}

#[test]
fn hostile_bytes_never_crash_the_import_reader() {
    let ignition = pack("ignition-tags");
    let (_, files) = ignition.generate(&demo(), 1, limits()).unwrap();
    kyubi_clr::proof::hostile_bytes(&[files[0].1.clone()], |bytes| {
        // Read whole or refused with a reason: both are answers; only a panic is not.
        let _ = ignition.import(bytes, limits());
        true
    })
    .unwrap();
}

#[test]
fn every_shipped_pack_reads_the_same_from_toml_and_from_strict_yaml() {
    let strict = kyubi_strict::Limits::shipped();
    for name in PACKS {
        let folder = root().join("generate/packs").join(name);
        let copy = std::env::temp_dir().join(format!("kyubi-pack-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&copy).unwrap();
        for file in std::fs::read_dir(&folder).unwrap() {
            let path = file.unwrap().path();
            if path.file_name().is_some_and(|n| n == "pack.toml") {
                let text = std::fs::read_to_string(&path).unwrap();
                let yaml = kyubi_strict::to_yaml(
                    &kyubi_strict::parse(&text, kyubi_strict::Format::Toml, strict).unwrap(),
                );
                std::fs::write(copy.join("pack.yaml"), yaml).unwrap();
            } else if path.is_file() {
                std::fs::copy(&path, copy.join(path.file_name().unwrap())).unwrap();
            }
        }
        // The same model: the same files, byte for byte, with the same digests.
        let (set, files) = pack(name).generate(&demo(), 7, limits()).unwrap();
        let (again, again_files) = Pack::load(&copy, limits())
            .unwrap()
            .generate(&demo(), 7, limits())
            .unwrap();
        assert!(set.same_files(&again), "{name}");
        assert_eq!(files, again_files, "{name}");
        std::fs::remove_dir_all(&copy).unwrap();
    }
}

#[test]
fn a_pack_can_stage_one_bounded_resource_per_model_item() {
    let dir = tempfile::tempdir().unwrap();
    let folder = write_pack(
        dir.path(),
        r#"
name = "resources"
version = "1"
licence = "MIT"
description = "One resource for each item"
[views]
machines = 1
[[file]]
each = "machines"
template = "view.json"
out = "view.json"
"#,
        &[("view.json", r#"{"id": {{ item.id }}}"#)],
    );
    let pack = Pack::load(&folder, limits()).unwrap();
    let mut model = demo();
    model.machines.retain(|m| !m.id.is_empty());
    model.machines[0].id = "../hostile/<machine>".into();
    let (set, files) = pack.generate(&model, 0, limits()).unwrap();
    assert_eq!(files.len(), model.machines.len());
    for ((path, bytes), machine) in files.iter().zip(&model.machines) {
        assert_eq!(path.split('/').count(), 2);
        assert!(!path.contains(".."));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(bytes).unwrap()["id"],
            machine.id
        );
    }
    model.machines.reverse();
    let (reordered, _) = pack.generate(&model, 0, limits()).unwrap();
    assert_eq!(set.files[0].path, reordered.files.last().unwrap().path);
    assert!(
        pack.generate(
            &model,
            0,
            Limits {
                files: 1,
                ..limits()
            }
        )
        .is_err()
    );
}

#[test]
fn overview_keeps_each_machines_own_members_units_and_range() {
    let signals = vec![
        signal("A", "level", "L", "f64be", "µm", Some((0.0, 4.0))),
        signal("B", "temperature", "T", "f64be", "", None),
    ];
    let kinds = [("A".into(), "tank".into()), ("B".into(), "tank".into())].into();
    let mut views = Views::new(demo().site, signals, vec![]).with_kinds(&kinds);
    views.representation_folder = Some(root().join("context/dictionary/representations/ont-001"));
    let connected = views
        .clone()
        .with_relations(vec![("B".into(), "A".into(), "feeds".into())]);
    let (_, project) = pack("perspective-site-project")
        .generate(&connected, 1, limits())
        .unwrap();
    let (_, canvas_bytes) = project
        .iter()
        .find(|(p, _)| p.ends_with("processCanvas/view.json"))
        .unwrap();
    let canvas: serde_json::Value = serde_json::from_slice(canvas_bytes).unwrap();
    assert_eq!(canvas["custom"]["order"], serde_json::json!(["B", "A"]));
    let vessels: Vec<_> = canvas["root"]["children"][0]["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "ia.symbol.vessel")
        .collect();
    assert_eq!(vessels.len(), 2);
    assert!(
        vessels
            .iter()
            .all(|v| v["propConfig"]["props.value.value"]["binding"].is_object())
    );
    let (_, connected_files) = pack("perspective-process-overview")
        .generate(&connected, 1, limits())
        .unwrap();
    let connected_view: serde_json::Value = serde_json::from_slice(
        &connected_files
            .iter()
            .find(|(p, _)| p == "view.json")
            .unwrap()
            .1,
    )
    .unwrap();
    assert_eq!(
        connected_view["root"]["children"][1]["custom"]["order"],
        serde_json::json!(["B", "A"])
    );
    assert_eq!(
        connected_view["custom"]["relations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (_, files) = pack("perspective-process-overview")
        .generate(&views, 1, limits())
        .unwrap();
    let (_, bytes) = files.iter().find(|(p, _)| p == "view.json").unwrap();
    let view: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    let cards = view["root"]["children"][2]["children"].as_array().unwrap();
    assert_eq!(cards.len(), 2);
    let first = &cards[0]["children"][3]["children"];
    let second = &cards[1]["children"][3]["children"];
    assert_eq!(first[2]["custom"]["member"], "level");
    assert_eq!(first[2]["custom"]["high"], 4.0);
    assert_eq!(first[1]["children"][0]["custom"]["unit"], "µm");
    assert_eq!(second[2]["custom"]["member"], "temperature");
    assert!(second[2]["custom"]["high"].is_null());
    let readout = &first[1]["children"][0];
    let tag = &readout["propConfig"]["props.text"]["binding"]["config"];
    assert_eq!(tag["references"]["1"], "{view.params.nodePath}");
    assert_eq!(tag["references"]["2"], "{this.custom.suffix}");
    assert!(
        first
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["meta"]["name"] == "Range")
            .unwrap()["propConfig"]["props.text"]["binding"]["config"]["expression"]
            .as_str()
            .unwrap()
            .contains('–')
    );
    assert!(bytes.windows("µm".len()).any(|w| w == "µm".as_bytes()));
    assert_eq!(view["custom"]["relations"], serde_json::json!([]));
}

#[test]
fn perspective_stages_each_kind_with_its_instances_and_live_read_only_members() {
    let profile = pack("perspective-machine-views");
    let mut signals = Vec::new();
    let mut kinds = std::collections::BTreeMap::new();
    for (machine, kind, member, encoding) in [
        ("A", "tank", "level", "f64be"),
        ("B", "tank", "level", "f64be"),
        ("C", "motor", "speed", "i32be"),
        ("D", "pump", "flow", "f32be"),
        ("E", "valve", "position", "f64be"),
        ("F", "unfamiliar", "raw", "bool"),
        ("G", "custom-pump", "flow", "f32be"),
    ] {
        let mut tag = signal(machine, member, member, encoding, "", None);
        tag.measure = Some(member.into());
        signals.push(tag);
        kinds.insert(machine.to_owned(), kind.to_owned());
    }
    for index in 0..55 {
        let leaf = format!("member-{index}");
        signals.push(signal("C", &leaf, &leaf, "bool", "", None));
    }
    let mut views = Views::new(demo().site, signals, vec![])
        .with_kinds(&kinds)
        .with_parents(
            [("custom-pump".into(), "pump".into())]
                .into_iter()
                .collect(),
        );
    let dictionary = root().join("context/dictionary");
    let select = |dir: &Path, id: &str| {
        kyubi_context::dictionary_pack::Dictionary::load(
            dir,
            &[id.to_owned()],
            std::num::NonZeroUsize::new(limits().file_bytes).unwrap(),
        )
        .unwrap()
        .representation_folder
    };
    views.representation_folder = select(&dictionary, "ONT-001");
    let render = |views: &Views| {
        let (_, files) = profile.generate(views, 1, limits()).unwrap();
        files
            .into_iter()
            .filter(|(path, _)| path.ends_with("/view.json"))
            .map(|(_, b)| {
                let view: serde_json::Value = serde_json::from_slice(&b).unwrap();
                (view["custom"]["kind"].as_str().unwrap().to_owned(), view)
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let first = render(&views);
    assert_eq!(first.len(), 6);
    assert_eq!(
        first["tank"]["root"]["children"][0]["props"]["options"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(first["motor"]["root"]["children"].as_array().unwrap().len() > 55);
    assert!(first["tank"].to_string().contains("ia.display.sparkline"));
    assert!(
        first["custom-pump"]
            .to_string()
            .contains("data:image/svg+xml")
    );
    assert!(
        first["unfamiliar"]
            .to_string()
            .contains("data:image/svg+xml")
    );
    assert!(
        !first["unfamiliar"]
            .to_string()
            .contains("ia.display.sparkline")
    );
    // The same loaded generator follows a different site's dictionary and runtime file.
    let other = tempfile::tempdir().unwrap();
    let dict = std::fs::read_to_string(dictionary.join("ont-001.toml"))
        .unwrap()
        .replace("id = \"ONT-001\"", "id = \"local-model\"")
        .replace("representations/ont-001", "artwork");
    std::fs::write(other.path().join("local.toml"), dict).unwrap();
    let language = std::fs::read_to_string(dictionary.join("languages/en.toml"))
        .unwrap()
        .replace("dictionary = \"ONT-001\"", "dictionary = \"local-model\"");
    std::fs::create_dir(other.path().join("languages")).unwrap();
    std::fs::write(other.path().join("languages/en.toml"), language).unwrap();
    let mut local = views.clone();
    local.representation_folder = select(other.path(), "local-model");
    let artwork = other.path().join("artwork");
    std::fs::create_dir(&artwork).unwrap();
    let file = artwork.join("pack.json");
    assert!(
        profile
            .generate(&local, 1, limits())
            .unwrap_err()
            .to_string()
            .contains("pack.json")
    );
    let mut data: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            views
                .representation_folder
                .as_ref()
                .unwrap()
                .join("pack.json"),
        )
        .unwrap(),
    )
    .unwrap();
    data["kinds"]["pump"]["symbol"] = "valve".into();
    data["meanings"]["level"] = "level-trace".into();
    data["widgets"]["level-trace"] = "site-trend".into();
    data["policy"]["trend_widgets"] = serde_json::json!(["site-trend"]);
    std::fs::write(&file, serde_json::to_vec(&data).unwrap()).unwrap();
    let other_views = render(&local);
    assert_ne!(
        first["pump"]["root"]["children"][1]["props"]["source"],
        other_views["pump"]["root"]["children"][1]["props"]["source"]
    );
    assert!(
        other_views["tank"]
            .to_string()
            .contains("ia.display.sparkline")
    );
    assert!(
        !other_views["pump"]
            .to_string()
            .contains("ia.display.sparkline")
    );
    std::fs::write(&file, b"{").unwrap();
    assert!(
        profile
            .generate(&local, 1, limits())
            .unwrap_err()
            .to_string()
            .contains("invalid representation pack")
    );
    std::fs::write(&file, vec![b' '; limits().file_bytes + 1]).unwrap();
    assert!(
        profile
            .generate(&local, 1, limits())
            .unwrap_err()
            .to_string()
            .contains("cannot read representation pack")
    );

    // An approved site pack can override inherited faceplate ordering and symbol selection.
    let dir = tempfile::tempdir().unwrap();
    let shipped = root().join("generate/packs/perspective-machine-views");
    for name in ["pack.toml", "view.json", "resource.json"] {
        std::fs::copy(shipped.join(name), dir.path().join(name)).unwrap();
    }
    let spec = dir.path().join("pack.toml");
    let mut text = std::fs::read_to_string(&spec).unwrap();
    text.push_str("\n[faceplates.custom-pump]\nstyle_class = 'Proof/Quiet'\n[faceplates.custom-pump.site_image]\npath = '/system/images/proof/pump.png'\nlicence = 'site-owned'\nstatus = 'cleared'\n");
    std::fs::write(spec, text).unwrap();
    let override_pack = Pack::load(dir.path(), limits()).unwrap();
    let (_, files) = override_pack.generate(&views, 1, limits()).unwrap();
    let inherited = first["custom-pump"]["root"]["children"][1]["props"]["source"].clone();
    let overridden = files
        .iter()
        .filter(|(p, _)| p.ends_with("/view.json"))
        .map(|(_, b)| serde_json::from_slice::<serde_json::Value>(b).unwrap())
        .find(|v| v["custom"]["kind"] == "custom-pump")
        .unwrap();
    assert_ne!(
        inherited,
        overridden["root"]["children"][1]["props"]["source"]
    );
    assert_eq!(
        overridden["root"]["props"]["style"]["classes"],
        "Proof/Quiet"
    );
    assert_eq!(
        overridden["root"]["children"][1]["props"]["source"],
        "/system/images/proof/pump.png"
    );
    views.meanings.insert("level".into(), "setpoint".into());
    assert!(
        !render(&views)["tank"]
            .to_string()
            .contains("ia.display.sparkline")
    );
    views.machines[0].signals[0].measure = Some("]bad/path".into());
    assert!(profile.generate(&views, 1, limits()).is_err());
    views.machines[0].signals[0].measure = Some("a".repeat(limits().name_chars + 1));
    assert!(profile.generate(&views, 1, limits()).is_err());
}

#[test]
fn viewers_read_the_same_site_precision_and_state_words() {
    let mut model = demo();
    model.representation_folder = Some(root().join("context/dictionary/representations/ont-001"));
    let mut formats = Vec::new();
    model.outputs = Some(renamed_readings_roles());
    for (name, suffix, field) in [
        (
            "perspective-site-project",
            "processCanvas/view.json",
            "readingFormat",
        ),
        ("perspective-process-overview", "view.json", "readingFormat"),
        ("fuxa-process", "site.json", "reading_format"),
    ] {
        let (_, files) = pack(name).generate(&model, 1, limits()).unwrap();
        let (_, bytes) = files
            .iter()
            .find(|(path, _)| path.ends_with(suffix))
            .unwrap();
        let document: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        let format = document.get("custom").unwrap_or(&document)[field].clone();
        assert_eq!(format["by_meaning"]["speed"], 0);
        assert_eq!(format["states"]["valve"]["state"][1], "Open");
        formats.push(format);
    }
    assert!(formats.windows(2).all(|pair| pair[0] == pair[1]));
}

#[test]
fn handbook_shows_the_selected_wording_beside_the_stable_measure() {
    let mut model = demo();
    let signal = model
        .machines
        .iter_mut()
        .flat_map(|m| &mut m.signals)
        .find(|s| s.measure.is_some())
        .unwrap();
    let alias = signal.measure.clone().unwrap();
    signal.measure_label = Some(kyubi_context_contract::RenderedLabel {
        text: "Velocidade".into(),
        source: kyubi_context_contract::LabelSource::Output,
    });
    let (_, files) = pack("site-handbook").generate(&model, 1, limits()).unwrap();
    assert!(files.iter().any(|(_, bytes)| {
        String::from_utf8_lossy(bytes).contains(&format!("{alias} (Velocidade)"))
    }));
}

#[test]
fn perspective_menu_and_process_view_share_display_names_without_changing_instance_ids() {
    let mut views = demo();
    views.representation_folder = Some(root().join("context/dictionary/representations/ont-001"));
    let owner = views.machines[0].id.clone();
    let label = "Transfer \"A\" & return";
    views.display_names.insert(owner.clone(), label.into());
    for (pack_name, suffix) in [
        ("perspective-site-project", "sitePage/view.json"),
        ("perspective-process-overview", "view.json"),
    ] {
        let (_, files) = pack(pack_name).generate(&views, 1, limits()).unwrap();
        let (_, bytes) = files.iter().find(|(p, _)| p.ends_with(suffix)).unwrap();
        let view: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(view["custom"]["names"][&owner], label);
        assert_eq!(view["params"]["device"], "");
        if pack_name == "perspective-site-project" {
            let children = &view["root"]["children"];
            assert_eq!(children[0]["children"][1]["type"], "ia.display.tree");
            assert_eq!(children[1]["props"]["path"], "overview");
            let canvas = files
                .iter()
                .find(|(p, _)| p.ends_with("processCanvas/view.json"))
                .unwrap();
            let drawing: serde_json::Value = serde_json::from_slice(&canvas.1).unwrap();
            assert_eq!(drawing["root"]["children"][0]["type"], "ia.container.coord");
            assert_eq!(
                drawing["custom"]["order"].as_array().unwrap().len(),
                views.machines.len()
            );
            assert!(drawing["root"]["children"][0]["props"]["pipes"].is_array());
        }
    }
}

#[test]
fn filed_points_reach_both_viewers_without_moving_an_unchanged_machine() {
    use kyubi_generator::views::DrawingPoint;
    let a = "area/a";
    let b = "area/b";
    let mut model = Views::new(
        demo().site,
        vec![
            signal(a, "speed", "Speed", "f64be", "rpm", None),
            signal(b, "level", "Level", "f64be", "m", Some((0., 4.))),
        ],
        vec![],
    )
    .with_kinds(
        &[(a.into(), "motor".into()), (b.into(), "tank".into())]
            .into_iter()
            .collect(),
    )
    .with_relations(vec![(a.into(), b.into(), "feeds".into())]);
    model.representation_folder = Some(root().join("context/dictionary/representations/ont-001"));
    let point = |x, y| DrawingPoint {
        frame: ("version".into(), "drawing".into()),
        size: [100, 100],
        offset: [x, y],
    };
    model.drawing_points.insert(a.into(), point(10, 20));
    model.drawing_points.insert(b.into(), point(30, 40));
    model.outputs = Some(renamed_readings_roles());
    for move_b in [false, true] {
        if move_b {
            model.drawing_points.insert(b.into(), point(30, 50));
        }
        let (_, fuxa) = pack("fuxa-process").generate(&model, 1, limits()).unwrap();
        let svg = fuxa
            .iter()
            .find(|(path, _)| path.ends_with("/area.svg"))
            .unwrap();
        let svg = std::str::from_utf8(&svg.1).unwrap();
        assert!(svg.contains("translate(195 355)"));
        assert!(svg.contains(if move_b {
            "translate(515 835)"
        } else {
            "translate(515 675)"
        }));
        assert!(!svg.contains("Automatic layout"));
        let (_, perspective) = pack("perspective-site-project")
            .generate(&model, 1, limits())
            .unwrap();
        let canvas = perspective
            .iter()
            .find(|(path, _)| path.ends_with("processCanvas/view.json"))
            .unwrap();
        let canvas: serde_json::Value = serde_json::from_slice(&canvas.1).unwrap();
        let nodes = canvas["root"]["children"][0]["children"]
            .as_array()
            .unwrap();
        let position = |owner: &str| {
            nodes
                .iter()
                .find(|n| n["meta"]["name"] == "Equipment" && n["custom"]["owner"] == owner)
                .unwrap()["position"]
                .clone()
        };
        assert_eq!(position(a)["x"], 202);
        assert_eq!(position(a)["y"], 362);
        assert_eq!(position(b)["y"], if move_b { 842 } else { 682 });
    }
}

#[test]
fn fifth_machine_on_a_branch_gets_its_own_column_and_pipe_from_the_pump() {
    let assets = [
        ("transfer/drive", "motor"),
        ("transfer/pump", "pump"),
        ("transfer/tank-a", "tank"),
        ("transfer/tank-b", "tank"),
        ("transfer/valve", "valve"),
    ];
    let signals: Vec<_> = assets
        .iter()
        .map(|(id, _)| signal(id, "sample", id, "f64be", "", None))
        .collect();
    let kinds = assets
        .iter()
        .map(|(id, kind)| (id.to_string(), kind.to_string()))
        .collect();
    let relations: Vec<_> = [
        ("transfer/drive", "transfer/pump", "drives"),
        ("transfer/pump", "transfer/tank-a", "feeds"),
        ("transfer/pump", "transfer/tank-b", "feeds"),
        ("transfer/tank-b", "transfer/valve", "feeds"),
    ]
    .map(|(a, b, k)| (a.into(), b.into(), k.into()))
    .into();
    let render = |signals, relations| {
        let mut model = Views::new(demo().site, signals, vec![])
            .with_kinds(&kinds)
            .with_relations(relations);
        model.representation_folder =
            Some(root().join("context/dictionary/representations/ont-001"));
        let (_, files) = pack("perspective-site-project")
            .generate(&model, 1, limits())
            .unwrap();
        let (_, bytes) = files
            .iter()
            .find(|(p, _)| p.ends_with("processCanvas/view.json"))
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(bytes).unwrap()
    };
    let canvas = render(signals.clone(), relations.clone());
    assert_eq!(
        canvas,
        render(
            signals.into_iter().rev().collect(),
            relations.into_iter().rev().collect()
        )
    );
    let area = &canvas["root"]["children"][0];
    let centers: std::collections::BTreeMap<_, _> = area["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|node| node["meta"]["name"] == "Equipment")
        .map(|node| {
            (
                node["custom"]["owner"].as_str().unwrap(),
                node["position"]["x"].as_i64().unwrap()
                    + node["position"]["width"].as_i64().unwrap() / 2,
            )
        })
        .collect();
    assert_eq!(centers.len(), 5);
    let pump = centers["transfer/pump"];
    let near = centers["transfer/tank-a"];
    let far = centers["transfer/tank-b"];
    assert!(
        centers["transfer/drive"] < pump
            && pump < near
            && near < far
            && far < centers["transfer/valve"]
    );
    let pipes = area["props"]["pipes"].as_array().unwrap();
    assert_eq!(pipes.len(), 4);
    let outlets: Vec<_> = pipes
        .iter()
        .filter(|p| p["origin"]["x"] == pump && p["name"] == "feeds")
        .collect();
    assert_eq!(outlets.len(), 2);
    assert!(
        outlets
            .iter()
            .any(|p| p["origin"]["connections"][0]["x"] == near)
    );
    assert!(outlets.iter().any(|p| {
        let elbow = &p["origin"]["connections"][0];
        elbow["y"].as_i64() < p["origin"]["y"].as_i64()
            && elbow["connections"][0]["connections"][0]["x"] == far
    }));
}

/// Exercise the emitted FUXA script against generated machine and signal identifiers.
#[test]
#[ignore = "native viewer proof requires Node.js"]
fn fuxa_freshness_follows_each_generated_signal_timestamp() {
    let mut model = demo();
    model.representation_folder = Some(root().join("context/dictionary/representations/ont-001"));
    let (_, files) = pack("fuxa-process").generate(&model, 1, limits()).unwrap();
    let set = tempfile::tempdir().unwrap();
    for name in ["freshness.js", "site.json"] {
        let (_, bytes) = files.iter().find(|(path, _)| path.ends_with(name)).unwrap();
        std::fs::write(set.path().join(name), bytes).unwrap();
    }
    let status = std::process::Command::new("node")
        .arg(root().join("tasks/lanes/second-scada-proof/check-freshness.mjs"))
        .arg(set.path())
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn output_view_requires_and_exposes_only_the_declared_physical_names() {
    let dir = tempfile::tempdir().unwrap();
    let folder = write_pack(
        dir.path(),
        r#"
name = "p"
version = "1"
licence = "MIT"
description = "output layout"
output_roles = ["measurement"]
[views]
outputs = 1
[[file]]
template = "t.txt"
out = "names.json"
"#,
        &[("t.txt", "{{json outputs}}")],
    );
    let pack = Pack::load(&folder, limits()).unwrap();
    let mut model = demo();
    assert!(
        pack.generate(&model, 0, limits())
            .unwrap_err()
            .to_string()
            .contains("verified layout")
    );
    let mut names = std::collections::BTreeMap::from([("point".into(), "sensor".into())]);
    model.outputs = Some(names.clone());
    assert!(
        pack.generate(&model, 0, limits())
            .unwrap_err()
            .to_string()
            .contains("required role measurement")
    );
    names.insert("measurement".into(), "site_samples".into());
    model.outputs = Some(names);
    let (_, files) = pack.generate(&model, 0, limits()).unwrap();
    let rendered: serde_json::Value = serde_json::from_slice(&files[0].1).unwrap();
    assert_eq!(rendered, serde_json::json!({"measurement":"site_samples"}));
}

/// A machine the model holds because a source declared it has no signal yet. It is a machine
/// of the views all the same: with its kind, in path order with the rest, an end of a relation,
/// and every shipped pack still writes its set with it there.
#[test]
fn a_declared_machine_with_no_signals_is_in_the_views_and_every_shipped_pack_writes_its_set() {
    let mut views = Views::new(
        Site {
            id: "works".into(),
            name: "Works".into(),
        },
        vec![signal("hall/p-1", "speed", "a1", "f32be", "rpm", None)],
        Vec::new(),
    )
    .with_declared(vec![
        // Declared and measured: the same machine, its signals kept, the kind taken.
        (vec!["hall".into(), "p-1".into()], Some("pump".into())),
        // Declared only.
        (
            vec!["filter-hall".into(), "t-302".into()],
            Some("tank".into()),
        ),
        (vec!["filter-hall".into(), "f-321".into()], None),
        // A declaration with no place is no machine.
        (Vec::new(), None),
    ])
    .with_relations(vec![(
        "filter-hall/t-302".into(),
        "hall/p-1".into(),
        "feeds".into(),
    )]);
    // The site's dictionary, as a site has it: some packs draw a machine by its kind.
    views.representation_folder = Some(root().join("context/dictionary/representations/ont-001"));
    let seen: Vec<_> = views
        .machines
        .iter()
        .map(|m| {
            (
                m.id.as_str(),
                m.xid.as_str(),
                m.kind.as_deref(),
                m.signals.len(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("filter-hall/f-321", "M1", None, 0),
            ("filter-hall/t-302", "M2", Some("tank"), 0),
            ("hall/p-1", "M3", Some("pump"), 1),
        ]
    );
    assert_eq!(views.relations.len(), 1);
    assert_eq!(
        (
            views.relations[0].from_xid.as_str(),
            views.relations[0].to_xid.as_str()
        ),
        ("M2", "M3")
    );
    views.outputs = Some(renamed_readings_roles());
    let mut packs: Vec<_> = std::fs::read_dir(root().join("generate/packs"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    packs.sort();
    assert!(packs.len() >= 2);
    for name in packs {
        let (set, files) = pack(&name)
            .generate(&views, 1, limits())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(set.files.len(), files.len(), "{name}");
        assert!(!files.is_empty(), "{name}");
    }
}

#[test]
fn repeated_files_keep_the_selected_output_and_distinguish_area_from_kind() {
    let dir = tempfile::tempdir().unwrap();
    let folder = write_pack(
        dir.path(),
        r#"
name = "grouped"
version = "1"
licence = "MIT"
description = "area and kind readings"
output_roles = ["measurement"]
[views]
outputs = 1
area_signals = 1
kind_signals = 1
[[file]]
template = "group.json"
out = "dashboard.json"
each = "area_signals"
[[file]]
template = "group.json"
out = "dashboard.json"
each = "kind_signals"
"#,
        &[(
            "group.json",
            r#"{"group":{{json item}}, "measurement":{{outputs.measurement}}}"#,
        )],
    );
    let pack = Pack::load(&folder, limits()).unwrap();
    let mut views = demo().with_kinds(
        &[(
            "press-shop/line-1/oven-1".into(),
            "press-shop/line-1".into(),
        )]
        .into(),
    );
    views.outputs = Some([("measurement".into(), "site_samples".into())].into());
    let (_, files) = pack.generate(&views, 0, limits()).unwrap();
    let groups: std::collections::BTreeMap<String, usize> = files
        .iter()
        .map(|(_, bytes)| {
            let file: serde_json::Value = serde_json::from_slice(bytes).unwrap();
            assert_eq!(file["measurement"], "site_samples");
            let group = &file["group"];
            (
                group["id"].as_str().unwrap().to_owned(),
                group["signals"].as_array().unwrap().len(),
            )
        })
        .collect();
    assert_eq!(groups["area_signals/press-shop/line-1"], 3);
    assert_eq!(groups["kind_signals/press-shop/line-1"], 1);
}

fn renamed_readings_roles() -> std::collections::BTreeMap<String, String> {
    [
        ("bucket", "evidence"),
        ("measurement", "site_samples"),
        ("time", "_time"),
        ("point", "sensor"),
        ("field_value", "reading"),
        // A readings output's value columns, one per kind (its format's row).
        ("field_value_f64", "reading"),
        ("field_value_i64", "reading_whole"),
        ("field_value_u64", "reading_count"),
        ("field_value_bool", "reading_flag"),
        ("tag_evidence_log", "journal"),
        ("tag_evidence_position", "ordinal"),
        // A live-values output's wire (MQTT): broker, topic parts and payload keys.
        ("setting_host", "127.0.0.1"),
        ("setting_port", "8883"),
        ("setting_tls", "true"),
        ("root", "kokonoe"),
        ("suffix", "state"),
        ("field_time", "readable.time"),
    ]
    .into_iter()
    .map(|(role, name)| (role.to_owned(), name.to_owned()))
    .collect()
}

#[test]
fn grafana_dashboards_use_the_selected_names_and_model_ranges() {
    let mut views = demo();
    views.outputs = Some(renamed_readings_roles());
    let (_, files) = pack("grafana-readings")
        .generate(&views, 1, limits())
        .unwrap();
    assert_eq!(files.len(), 3);
    for (_, bytes) in files {
        let dashboard: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let panel = &dashboard["panels"][0];
        for target in panel["targets"].as_array().unwrap() {
            let query = target["query"].as_str().unwrap();
            for name in [
                "site_samples",
                "sensor",
                "reading",
                "reading_whole",
                "reading_count",
                "reading_flag",
                "journal",
                "ordinal",
            ] {
                assert!(query.contains(&format!("\"{name}\"")), "{query}");
            }
        }
        if dashboard["title"] == "vessel" {
            let props = panel["fieldConfig"]["overrides"][0]["properties"]
                .as_array()
                .unwrap();
            assert!(props.iter().any(|p| p["id"] == "min" && p["value"] == 0.0));
            assert!(
                props
                    .iter()
                    .any(|p| p["id"] == "max" && p["value"] == 300.0)
            );
        }
    }
}

#[test]
fn grafana_queries_disambiguate_the_same_address_on_two_devices() {
    let mut model = demo();
    let mut roles = renamed_readings_roles();
    roles.insert("source".into(), "source_station".into());
    model.outputs = Some(roles);
    for machine in &mut model.machines {
        for signal in &mut machine.signals {
            signal.address = "counter".into();
            signal.device.clone_from(&machine.xid);
        }
    }
    let (_, files) = pack("grafana-readings")
        .generate(&model, 1, limits())
        .unwrap();
    for (_, bytes) in files {
        let file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for target in file["panels"][0]["targets"].as_array().unwrap() {
            let signal = model
                .machines
                .iter()
                .flat_map(|m| &m.signals)
                .find(|s| target["refId"] == s.xid)
                .unwrap();
            let query = target["query"].as_str().unwrap();
            assert!(query.contains(&format!(
                r#"r["sensor"] == "counter" and r["source_station"] == "{}""#,
                signal.device
            )));
        }
    }
}

/// The FUXA process pack reads the live-values output's messages as they are now (hole 60): the
/// reading's value and time sit one level down (`readable.value`, `readable.time`), and FUXA
/// looks up only top-level keys, so each reading tag takes the whole message and the pack's own
/// read script walks the field the signed map names. Proven end to end: the generated SQL is run
/// by sqlite3 into a FUXA project database, and that database's tags and script are run, as FUXA
/// 1.3.6 runs them (devices/mqtt/index.js, devices/device-utils.js, scripts/msm.js), against a
/// message the CLR writer really encoded; the freshness script reads the time it gives.
#[test]
#[ignore = "needs sqlite3 and Node.js (the build host has both): cargo test --ignored"]
fn the_fuxa_pack_reads_value_and_time_from_a_real_encoded_message() {
    use kyubi_clr::seal::Typed;
    let mut model = demo();
    model.representation_folder = Some(root().join("context/dictionary/representations/ont-001"));
    let mut roles = renamed_readings_roles();
    roles.insert("field_value".into(), "readable.value".into());
    roles.insert("field_time".into(), "readable.time".into());
    model.outputs = Some(roles);
    let (set, files) = pack("fuxa-process").generate(&model, 1, limits()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for (path, bytes) in &files {
        let target = dir.path().join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, bytes).unwrap();
    }
    let manifest = serde_json::json!({
        "files": set.files.iter().map(|f| serde_json::json!({"path": f.path})).collect::<Vec<_>>(),
    });
    std::fs::write(dir.path().join("generated-set.json"), manifest.to_string()).unwrap();
    let sqlite = |args: &[&str]| {
        let out = std::process::Command::new("sqlite3")
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    sqlite(&["project.db", ".read project.sql"]);
    let device = sqlite(&[
        "project.db",
        "SELECT value FROM devices WHERE name='d_site'",
    ]);
    let scripts = sqlite(&[
        "project.db",
        "SELECT json_group_array(json(value)) FROM scripts",
    ]);
    // A message the live-values output's format really writes: one reading, value 42.5.
    let log = kyubi_core::testing::sample_log();
    let envelopes = kyubi_clr::writer::matrix::readings(&log, &[Typed::F64(42.5)]);
    let mut writer = kyubi_clr::writer::Writer::shipped("readable-json@2").unwrap();
    writer.open(log);
    let message = writer.bodies(&envelopes).unwrap().items.remove(0).1;
    let body: serde_json::Value = serde_json::from_slice(message.bytes()).unwrap();
    let time = body["readable"]["time"].clone();
    assert!(!time.is_null(), "{body}");
    // FUXA, as data: every tag of the device receives the message on its topic.
    let harness = r#"
const fs = require('fs');
const [device, scripts, message, freshness] = process.argv.slice(1).map(f => fs.readFileSync(f, 'utf8'));
const loaded = {};
for (const s of JSON.parse(scripts)) {
  const params = s.parameters.map(p => p.name).join(',');
  const source = `${s.sync ? '' : 'async'} function ${s.name} (${params}) { try { ${s.code} \n} catch (fuxaError) { return JSON.stringify(fuxaError); } }`;
  loaded[s.id] = { script: s, fn: new Function(`return (${source});`)() };
}
(async () => {
  const values = {};
  for (const tag of Object.values(JSON.parse(device).tags)) {
    let raw = message;
    if (tag.type === 'json' && tag.options && tag.options.subs && tag.memaddress) {
      const sub = JSON.parse(raw)[tag.memaddress];
      raw = sub === undefined || sub === null ? undefined : sub;
    }
    if (tag.scaleReadFunction) {
      const extra = tag.scaleReadParams ? JSON.parse(tag.scaleReadParams).map(p => p.value) : [];
      raw = await loaded[tag.scaleReadFunction].fn(raw, ...extra);
    }
    values[tag.id] = raw === undefined ? null : raw;
  }
  const shown = {};
  const run = new Function('$getTag', '$setTag', `return (async () => { ${freshness} })();`);
  await run(id => values[id], async (id, v) => { shown[id] = v; });
  console.log(JSON.stringify({ values, shown }));
})();
"#;
    let write = |name: &str, text: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    let out = std::process::Command::new("node")
        .arg("-e")
        .arg(harness)
        .arg(write("device.json", device.trim().as_bytes()))
        .arg(write("scripts.json", scripts.trim().as_bytes()))
        .arg(write("message.json", message.bytes()))
        .arg(dir.path().join("freshness.js"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let values = result["values"].as_object().unwrap();
    let readings: Vec<_> = values.keys().filter(|k| k.starts_with("t_")).collect();
    assert!(!readings.is_empty(), "{result}");
    for key in readings {
        assert_eq!(values[key], 42.5, "{key}: {result}");
        let stamp = format!("stamp_{}", &key[2..]);
        assert_eq!(values[&stamp], time, "{stamp}: {result}");
        // The freshness script reads the time: an age in seconds, never "Awaiting reading".
        let age = &result["shown"][format!("age_{}", &key[2..])];
        assert!(
            age.as_str().is_some_and(|a| a.ends_with(" s ago")),
            "{key}: {result}"
        );
    }
}
