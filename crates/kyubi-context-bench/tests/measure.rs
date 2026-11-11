//! Task 012 acceptance tests against offline, independent fixtures.
#![allow(clippy::unwrap_used)]
use kyubi_context_bench::{
    Answer, Config, Counts, Coverage, Field, Predictions, Set, Tag, baseline, default_root,
    gaps_text, generate, public_sets, score, score_predictions,
};
use std::{collections::BTreeMap, fs, path::Path};

fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, out);
            } else {
                out.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    visit(dir, dir, &mut out);
    out
}

fn copy_tree(from: &Path, to: &Path) {
    for (path, bytes) in tree(from) {
        let dest = to.join(path);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::write(dest, bytes).unwrap();
    }
}

#[test]
fn same_seed_is_byte_identical_and_empty_packs_never_guess() {
    let temp = tempfile::tempdir().unwrap();
    let root = default_root();
    let a = generate(&root, 1, &temp.path().join("a"), None).unwrap();
    generate(&root, 1, &temp.path().join("b"), None).unwrap();
    assert_eq!(tree(&temp.path().join("a")), tree(&temp.path().join("b")));
    generate(&root, 2, &temp.path().join("c"), None).unwrap();
    assert_ne!(tree(&temp.path().join("a")), tree(&temp.path().join("c")));
    let report = score(&root, &a, None, true).unwrap();
    assert_eq!(report.total.right, 0);
    assert_eq!(report.total.wrong, 0);
    assert!(report.total.unsure > 0);
    assert_eq!(report.total.unsure, report.total.uncovered);
    let labelled: usize = a
        .iter()
        .map(|d| {
            Set::load(d, &Config::load(&root).unwrap().fields)
                .unwrap()
                .answers
                .len()
        })
        .sum();
    assert_eq!(report.total.unsure as usize, labelled);
}

#[test]
fn scorer_counts_five_rows_including_uncovered_as_gap_never_wrong() {
    let fields = vec![Field {
        id: "meaning".into(),
        column: "arbitrary".into(),
    }];
    let tags = (0..5)
        .map(|i| Tag {
            id: i.to_string(),
            style: if i == 4 { "other" } else { "demo" }.into(),
            name: "Unknown token".into(),
            path: "[]".into(),
            unit: String::new(),
            parent_type: String::new(),
        })
        .collect();
    let answers = (0..5)
        .map(|i| Answer {
            tag_id: i.to_string(),
            field: "meaning".into(),
            concept: if i >= 3 { "uncovered" } else { "covered" }.into(),
            review: "DRAFT".into(),
        })
        .collect();
    let sets = [Set {
        id: "five".into(),
        tags,
        answers,
    }];
    let p = Predictions::from([
        (("0".into(), "meaning".into()), "term".into()),
        (("1".into(), "meaning".into()), "wrong".into()),
        (("3".into(), "meaning".into()), "unexpected".into()),
    ]);
    let coverage = Coverage::from([("covered".into(), "term".into())]);
    let r = score_predictions(&sets, &fields, &[p], &coverage).unwrap();
    let expected = Counts {
        right: 1,
        wrong: 1,
        unsure: 3,
        uncovered: 2,
    };
    assert_eq!(r.total, expected);
    assert_eq!(r.fields["meaning"], expected);
    assert_eq!(r.sets["five"], expected);
    assert_eq!(
        r.styles["other"],
        Counts {
            unsure: 1,
            uncovered: 1,
            ..Default::default()
        }
    );
    assert_eq!(r.review["DRAFT"], 5);
    assert_eq!(
        r.gaps.iter().find(|g| g.kind == "concept").unwrap().count,
        2
    );
    assert_eq!(
        r.gaps.iter().find(|g| g.value == "unknown").unwrap().count,
        4
    );
    assert!(r.gaps.windows(2).all(|w| w[0].count >= w[1].count));
}

#[test]
fn folders_discover_new_world_style_public_set_and_score_field_without_engine_changes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("bench");
    copy_tree(&default_root(), &root);
    let original = fs::read_to_string(root.join("world/process.toml")).unwrap();
    fs::write(
        root.join("world/new.toml"),
        original.replace("process-world", "additional-world"),
    )
    .unwrap();
    let style = fs::read_to_string(root.join("styles/rockwell.toml")).unwrap();
    fs::write(
        root.join("styles/new.toml"),
        style.replace("id = \"rockwell\"", "id = \"new-style\""),
    )
    .unwrap();
    let mut config = fs::read_to_string(root.join("score.toml")).unwrap();
    config = config.replace(
        "{ id = \"machine\",",
        "{ id = \"new-field\", column = \"custom_cell\" },\n  { id = \"machine\",",
    );
    fs::write(root.join("score.toml"), config).unwrap();
    let sets = generate(&root, 5, &temp.path().join("sets"), Some(2)).unwrap();
    assert!(
        sets.iter()
            .any(|p| p.ends_with("additional-world--new-style"))
    );
    let public = root.join("public/another");
    fs::create_dir_all(&public).unwrap();
    fs::write(
        public.join("tags.csv"),
        "id,style,name,path,unit,parent_type\na,novel,unfamiliar,[],PIN,\n",
    )
    .unwrap();
    fs::write(
        public.join("answers.csv"),
        "tag_id,field,concept,review\na,new-field,world.uncovered,DRAFT\n",
    )
    .unwrap();
    fs::write(
        public.join("SOURCE.md"),
        "DRAFT: independently authored test fixture",
    )
    .unwrap();
    fs::write(public.join("LICENSE"), "Test fixture").unwrap();
    assert!(public_sets(&root).unwrap().contains(&public));
    let r = score(&root, &[], None, true).unwrap();
    assert_eq!(r.fields["new-field"].unsure, 1);
    assert_eq!(r.styles["novel"].unsure, 1);
}

#[test]
fn missing_coverage_is_all_uncovered_even_with_real_predictions() {
    let temp = tempfile::tempdir().unwrap();
    let root = default_root();
    let config = Config::load(&root).unwrap();
    let profile = root.join(config.shipped);
    let custom = temp.path().join("pack");
    fs::create_dir_all(&custom).unwrap();
    let source = fs::read_to_string(profile.join("profile.toml")).unwrap();
    // Relocate a profile without changing any vocabulary or prediction implementation.
    let value: toml::Value = toml::from_str(&source).unwrap();
    let mut value = value.as_table().unwrap().clone();
    for field in ["schema_directory", "naming_directory", "dictionary"] {
        let resolved = profile
            .join(value[field].as_str().unwrap())
            .canonicalize()
            .unwrap();
        value.insert(
            field.into(),
            toml::Value::String(resolved.to_string_lossy().into_owned()),
        );
    }
    fs::write(
        custom.join("profile.toml"),
        toml::to_string(&value).unwrap(),
    )
    .unwrap();
    let sets = generate(&root, 1, &temp.path().join("generated"), Some(2)).unwrap();
    let r = score(&root, &sets, Some(&custom), false).unwrap();
    assert_eq!(r.total.right, 0);
    assert_eq!(r.total.wrong, 0);
    assert_eq!(r.total.unsure, r.total.uncovered);
}

#[test]
fn committed_baseline_reproduces_and_public_sources_have_licences_and_draft_keys() {
    let root = default_root();
    let temp = tempfile::tempdir().unwrap();
    for dir in public_sets(&root).unwrap() {
        assert!(!fs::read(dir.join("LICENSE")).unwrap().is_empty());
        let source = fs::read_to_string(dir.join("SOURCE.md")).unwrap();
        assert!(source.contains("https://") && source.contains("SHA-256"));
        let set = Set::load(&dir, &Config::load(&root).unwrap().fields).unwrap();
        assert!(set.answers.iter().all(|a| a.review == "DRAFT"));
        assert!(set.tags.len() <= 300);
    }
    let reports = baseline(&root, &temp.path().join("generated")).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("baseline.json")).unwrap(),
        format!("{}\n", serde_json::to_string_pretty(&reports).unwrap())
    );
    assert_eq!(
        fs::read_to_string(root.join("gaps.txt")).unwrap(),
        gaps_text(&reports)
    );
}

#[test]
fn invalid_rates_duplicate_ids_and_output_reuse_fail_visibly() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("bench");
    copy_tree(&default_root(), &root);
    let mess = fs::read_to_string(root.join("mess.toml")).unwrap();
    fs::write(
        root.join("mess.toml"),
        mess.replace("typo = 0.08", "typo = 1.5"),
    )
    .unwrap();
    assert!(generate(&root, 1, &temp.path().join("out"), Some(1)).is_err());
    fs::write(root.join("mess.toml"), mess).unwrap();
    generate(&root, 1, &temp.path().join("out"), Some(1)).unwrap();
    assert!(generate(&root, 1, &temp.path().join("out"), Some(1)).is_err());
    fs::copy(
        root.join("styles/rockwell.toml"),
        root.join("styles/duplicate.toml"),
    )
    .unwrap();
    assert!(generate(&root, 1, &temp.path().join("out2"), Some(1)).is_err());
}

#[test]
fn cli_generate_twice_and_score_each_profile_reproduce_committed_bytes() {
    let root = default_root();
    let temp = tempfile::tempdir().unwrap();
    for name in ["first", "second"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_kyubi-context-bench"))
            .args(["generate", "--seed", "1", "--out"])
            .arg(temp.path().join(name))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(
        tree(&temp.path().join("first")),
        tree(&temp.path().join("second"))
    );
    let mut dirs: Vec<_> = fs::read_dir(temp.path().join("first"))
        .unwrap()
        .map(|d| d.unwrap().path())
        .collect();
    dirs.sort();
    dirs.extend(public_sets(&root).unwrap());
    let baseline: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("baseline.json")).unwrap()).unwrap();
    for (profile, option) in [("shipped", None), ("empty", Some("--empty"))] {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_kyubi-context-bench"));
        command.args(["score", "--json", "--set"]).args(&dirs);
        if let Some(option) = option {
            command.arg(option);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report, baseline[profile]);
    }
}

#[test]
fn noise_changes_observations_not_truth_and_duplicates_keep_distinct_ids() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("bench");
    copy_tree(&default_root(), &root);
    let original = fs::read_to_string(root.join("mess.toml")).unwrap();
    let mut mess: toml::Value = toml::from_str(&original).unwrap();
    for key in [
        "abbreviation",
        "typo",
        "second_language",
        "missing_unit",
        "duplicate",
        "spare_diagnostic",
    ] {
        mess[key] = toml::Value::Float(0.0);
    }
    fs::write(root.join("mess.toml"), toml::to_string(&mess).unwrap()).unwrap();
    let clean = generate(&root, 17, &temp.path().join("clean"), Some(1)).unwrap();
    for key in ["abbreviation", "typo", "second_language", "missing_unit"] {
        mess[key] = toml::Value::Float(1.0);
    }
    fs::write(root.join("mess.toml"), toml::to_string(&mess).unwrap()).unwrap();
    let noisy = generate(&root, 17, &temp.path().join("noisy"), Some(1)).unwrap();
    // Each event consumes the same RNG draw regardless of probability, except
    // typo-position sampling. Use single-instance truth to isolate its effect.
    let fields = Config::load(&root).unwrap().fields;
    for (clean, noisy) in clean.iter().zip(&noisy) {
        assert_eq!(
            fs::read(clean.join("answers.csv")).unwrap(),
            fs::read(noisy.join("answers.csv")).unwrap()
        );
    }
    assert!(noisy.iter().all(|d| {
        Set::load(d, &fields)
            .unwrap()
            .tags
            .iter()
            .all(|t| t.unit.is_empty())
    }));
    assert_ne!(
        fs::read(clean[0].join("tags.csv")).unwrap(),
        fs::read(noisy[0].join("tags.csv")).unwrap()
    );
    mess["typo"] = toml::Value::Float(0.0);
    mess["duplicate"] = toml::Value::Float(1.0);
    mess["spare_diagnostic"] = toml::Value::Float(1.0);
    fs::write(root.join("mess.toml"), toml::to_string(&mess).unwrap()).unwrap();
    let special = generate(&root, 17, &temp.path().join("special"), Some(3)).unwrap();
    let declared: std::collections::BTreeSet<_> = mess["special"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["answers"]["quantity"].as_str().unwrap())
        .collect();
    for dir in special {
        let set = Set::load(&dir, &fields).unwrap();
        let (pairs, remainder) = set.tags.as_chunks::<2>();
        assert!(remainder.is_empty());
        for pair in pairs {
            assert_ne!(pair[0].id, pair[1].id);
            assert_eq!(pair[0].name, pair[1].name);
        }
        assert!(
            set.answers
                .iter()
                .filter(|a| a.field == "quantity")
                .all(|a| declared.contains(a.concept.as_str()))
        );
    }
}

#[test]
fn world_places_asset_names_and_signal_sorts_are_measured_from_data() {
    let root = default_root();
    let world: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("world/process.toml")).unwrap()).unwrap();
    let equipment = world["equipment"].as_array().unwrap();
    let machines: std::collections::BTreeSet<_> = equipment
        .iter()
        .map(|e| e["concept"].as_str().unwrap())
        .collect();
    let quantities: std::collections::BTreeSet<_> = equipment
        .iter()
        .flat_map(|e| e["signals"].as_array().unwrap())
        .map(|s| s["concept"].as_str().unwrap())
        .collect();
    let sorts: std::collections::BTreeSet<_> = equipment
        .iter()
        .flat_map(|e| e["signals"].as_array().unwrap())
        .map(|s| s["sort"].as_str().unwrap())
        .collect();
    assert!(machines.len() >= 12 && quantities.len() >= 12);
    assert_eq!(sorts.len(), 4);
    let temp = tempfile::tempdir().unwrap();
    let dirs = generate(
        &root,
        1,
        &temp.path().join("samples"),
        Some(equipment.len()),
    )
    .unwrap();
    let config = Config::load(&root).unwrap();
    for dir in &dirs {
        let set = Set::load(dir, &config.fields).unwrap();
        let found: std::collections::BTreeSet<_> = set
            .answers
            .iter()
            .filter(|a| a.field == "machine")
            .map(|a| a.concept.as_str())
            .collect();
        assert_eq!(found, machines);
        for tag in &set.tags {
            let path: Vec<String> = serde_json::from_str(&tag.path).unwrap();
            assert_eq!(path.last(), Some(&tag.name));
            assert!(path.len() >= world["levels"].as_array().unwrap().len());
            for field in ["facility", "production_block", "workcell", "asset"] {
                assert!(
                    set.answers
                        .iter()
                        .any(|a| a.tag_id == tag.id && a.field == field)
                );
            }
            assert!(path.iter().all(|p| !p.is_empty()));
        }
    }
    let report = score(&root, &dirs, None, false).unwrap();
    for field in ["facility", "production_block", "workcell", "asset"] {
        let counts = &report.fields[field];
        assert!(counts.right + counts.wrong + counts.unsure > 0);
        assert_eq!(
            counts.uncovered, 0,
            "place/name coverage must exist independently of guesses"
        );
    }
    assert!(report.fields["production_block"].right > 0);
    assert!(report.fields["workcell"].right > 0);
    assert!(report.fields["asset"].right > 0);
}

#[test]
fn arbitrary_hierarchy_vocabulary_and_rendered_place_changes_need_no_engine_edits() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("bench");
    copy_tree(&default_root(), &root);
    let original = fs::read_to_string(root.join("world/process.toml")).unwrap();
    fs::write(
        root.join("world/process.toml"),
        original.replace(
            "id = \"campus\", field = \"facility\"",
            "id = \"geography\", field = \"custom_place\"",
        ),
    )
    .unwrap();
    let original = fs::read_to_string(root.join("score.toml")).unwrap();
    fs::write(
        root.join("score.toml"),
        original.replace("id = \"facility\"", "id = \"custom_place\""),
    )
    .unwrap();
    for entry in fs::read_dir(root.join("styles")).unwrap() {
        let path = entry.unwrap().path();
        let original = fs::read_to_string(&path).unwrap();
        fs::write(path, original.replace("{campus}", "{geography}")).unwrap();
    }
    let dirs = generate(&root, 9, &temp.path().join("samples"), Some(2)).unwrap();
    let report = score(&root, &dirs, None, true).unwrap();
    assert!(report.fields["custom_place"].unsure > 0);
    assert!(!report.fields.contains_key("facility"));
    // A different ancestor at the same depth has to be rejected, not silently flattened.
    let mut world: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("world/process.toml")).unwrap()).unwrap();
    let locations = world["locations"].as_table_mut().unwrap();
    let mut paths: Vec<_> = locations.values().cloned().collect();
    paths[1][0] = paths[0][0].clone();
    paths[1][1] = paths[0][1].clone();
    paths[0][0] = toml::Value::String("place.ridge".into());
    locations.insert("conflict-a".into(), paths[0].clone());
    locations.insert("conflict-b".into(), paths[1].clone());
    fs::write(
        root.join("world/process.toml"),
        toml::to_string(&world).unwrap(),
    )
    .unwrap();
    assert!(generate(&root, 9, &temp.path().join("invalid"), Some(1)).is_err());
}

#[test]
fn process_public_nodeset_adds_independently_labelled_readings_not_just_metadata() {
    let root = default_root();
    let config = Config::load(&root).unwrap();
    let set = Set::load(&root.join("public/ua-padim-process"), &config.fields).unwrap();
    assert!(!set.tags.is_empty() && set.tags.len() <= 300);
    assert_eq!(set.answers.len(), set.tags.len());
    assert!(
        set.answers
            .iter()
            .all(|a| a.review == "DRAFT" && a.concept.starts_with("quantity."))
    );
    let quantities: std::collections::BTreeSet<_> =
        set.answers.iter().map(|a| a.concept.as_str()).collect();
    assert!(
        quantities.contains("quantity.thermal")
            && quantities.contains("quantity.pressure")
            && quantities.contains("quantity.throughput")
    );
    let source = fs::read_to_string(root.join("public/ua-padim-process/SOURCE.md")).unwrap();
    let first_source = fs::read_to_string(root.join("public/ua-di/SOURCE.md")).unwrap();
    let revision = first_source
        .split("Revision: `")
        .nth(1)
        .unwrap()
        .split('`')
        .next()
        .unwrap();
    assert!(source.contains(revision));
}
