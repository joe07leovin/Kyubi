//! Offline context measurement and data-only role acceptance tests.
#![allow(clippy::unwrap_used)]
use kyubi_context_bench::{
    Answer, Assignment, Comparison, Config, Counts, Coverage, Field, Predictions, Set, Tag,
    baseline, default_root, gaps_text, generate, generate_role, public_sets, score,
    score_predictions,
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

fn visible_fixture() -> Vec<Assignment> {
    vec![Assignment {
        role: "fixture".into(),
        gaps: true,
    }]
}

fn mapping_schema() -> kyubi_context::mapping_schema::MappingSchema {
    let root = default_root();
    let config = Config::load(&root).unwrap();
    let dir = root.join(config.shipped);
    let profile: toml::Value =
        toml::from_str(&fs::read_to_string(dir.join("profile.toml")).unwrap()).unwrap();
    let names = |key: &str| {
        profile[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let engine = kyubi_context::schema_pack::Catalog::load(
        &dir.join(profile["schema_directory"].as_str().unwrap()),
        config.pack_budget,
    )
    .unwrap()
    .select(&kyubi_context::schema_pack::Selection {
        packs: names("schema"),
        ..Default::default()
    })
    .unwrap()
    .with_naming(
        kyubi_context::naming_pack::Naming::load(
            &dir.join(profile["naming_directory"].as_str().unwrap()),
            &names("naming"),
            config.pack_budget,
        )
        .unwrap(),
    );
    engine.mapping_schema().unwrap()
}

fn vocabulary_answers(dir: &Path, fields: &[Field]) -> Vec<(String, String, String)> {
    Set::load(dir, fields)
        .unwrap()
        .answers
        .into_iter()
        .filter(|a| {
            fields
                .iter()
                .any(|f| f.id == a.field && f.comparison == Comparison::Concept)
        })
        .map(|a| (a.tag_id, a.field, a.concept))
        .collect()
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
    assert!(report.total.unsure > report.total.uncovered);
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
        comparison: Comparison::Concept,
        source: None,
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
    let r = score_predictions(
        &sets,
        &fields,
        &[p],
        &coverage,
        &mapping_schema(),
        &visible_fixture(),
    )
    .unwrap();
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
fn missing_vocabulary_coverage_does_not_hide_correct_identity_predictions() {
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
    for field in Config::load(&root)
        .unwrap()
        .fields
        .iter()
        .filter(|f| f.comparison == Comparison::Concept)
    {
        let counts = &r.fields[&field.id];
        assert_eq!(counts.right, 0);
        assert_eq!(counts.wrong, 0);
        assert_eq!(counts.unsure, counts.uncovered);
    }
    assert!(r.fields["asset"].right > 0);
    assert_eq!(r.fields["asset"].uncovered, 0);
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
            .current_dir(temp.path())
            .arg("--root")
            .arg(&root)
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
    let config = Config::load(&root).unwrap();
    for (profile, definition) in &config.profiles {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_kyubi-context-bench"));
        command
            .current_dir(temp.path())
            .arg("--root")
            .arg(&root)
            .args(["score", "--json", "--set"])
            .args(&dirs);
        if definition.empty {
            command.arg("--empty");
        } else {
            command
                .arg("--packs")
                .arg(root.join(definition.packs.as_ref().unwrap()));
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            report["roles"][&config.default_role],
            baseline[profile]["roles"][&config.default_role]
        );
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
            vocabulary_answers(clean, &fields),
            vocabulary_answers(noisy, &fields)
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
            assert!(!path.is_empty());
            let style: toml::Value = toml::from_str(
                &fs::read_to_string(root.join("styles").join(format!("{}.toml", tag.style)))
                    .unwrap(),
            )
            .unwrap();
            for field in config
                .fields
                .iter()
                .filter(|f| f.comparison == Comparison::Identity)
            {
                let placeholder = format!("{{{}}}", field.source.as_ref().unwrap());
                let segment = style["path"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .position(|v| v.as_str().unwrap() == placeholder);
                let answer = set
                    .answers
                    .iter()
                    .find(|a| a.tag_id == tag.id && a.field == field.id);
                assert_eq!(
                    answer.map(|a| a.concept.as_str()),
                    segment.map(|i| path[i].as_str())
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
            "identity comparisons never depend on vocabulary coverage"
        );
    }
}

#[test]
fn style_data_spells_the_same_place_and_asset_differently_including_flat_paths() {
    let root = default_root();
    let world: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("world/process.toml")).unwrap()).unwrap();
    let styles: Vec<toml::Value> = fs::read_dir(root.join("styles"))
        .unwrap()
        .map(|e| toml::from_str(&fs::read_to_string(e.unwrap().path()).unwrap()).unwrap())
        .collect();
    let mut concepts: std::collections::BTreeSet<_> = world["locations"]
        .as_table()
        .unwrap()
        .values()
        .flat_map(|p| p.as_array().unwrap())
        .map(|p| p.as_str().unwrap())
        .collect();
    concepts.extend(
        world["equipment"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap()),
    );
    for concept in concepts {
        let aliases: std::collections::BTreeSet<_> = styles
            .iter()
            .map(|s| s["words"][concept].as_str().unwrap())
            .collect();
        assert_eq!(
            aliases.len(),
            styles.len(),
            "same identity needs distinct source spellings: {concept}"
        );
        for style in &styles {
            for transformation in ["abbreviations", "second_language"] {
                let alias = style[transformation][concept].as_str().unwrap();
                assert!(!alias.is_empty());
                assert_ne!(alias, style["words"][concept].as_str().unwrap());
            }
        }
    }
    assert!(
        styles
            .iter()
            .any(|s| s["path"].as_array().unwrap().len() == 1)
    );
    for style in styles {
        let template = style["name"].as_str().unwrap();
        assert!(template.contains("{asset}"));
        for level in world["levels"].as_array().unwrap() {
            assert!(template.contains(&format!("{{{}}}", level["id"].as_str().unwrap())));
        }
    }
}

#[test]
fn existing_typo_rate_reaches_place_and_asset_names_without_changing_truth() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("bench");
    copy_tree(&default_root(), &root);
    let mut mess: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("mess.toml")).unwrap()).unwrap();
    for rate in [
        "abbreviation",
        "typo",
        "second_language",
        "missing_unit",
        "duplicate",
        "spare_diagnostic",
    ] {
        mess[rate] = toml::Value::Float(0.0);
    }
    fs::write(root.join("mess.toml"), toml::to_string(&mess).unwrap()).unwrap();
    let world: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("world/process.toml")).unwrap()).unwrap();
    let size = world["equipment"].as_array().unwrap().len();
    let clean = generate(&root, 17, &temp.path().join("clean"), Some(size)).unwrap();
    mess["typo"] = toml::Value::Float(1.0);
    fs::write(root.join("mess.toml"), toml::to_string(&mess).unwrap()).unwrap();
    let noisy = generate(&root, 17, &temp.path().join("noisy"), Some(size)).unwrap();
    let fields = Config::load(&root).unwrap().fields;
    for (clean, noisy) in clean.iter().zip(noisy) {
        assert_eq!(
            fs::read(clean.join("answers.csv")).unwrap(),
            fs::read(noisy.join("answers.csv")).unwrap()
        );
        let clean = Set::load(clean, &fields).unwrap();
        let noisy = Set::load(&noisy, &fields).unwrap();
        let style: toml::Value = toml::from_str(
            &fs::read_to_string(
                root.join("styles")
                    .join(format!("{}.toml", clean.tags[0].style)),
            )
            .unwrap(),
        )
        .unwrap();
        let mut place_changed = false;
        let mut asset_changed = false;
        for (original, damaged) in clean.tags.iter().zip(noisy.tags) {
            let removed = original
                .name
                .char_indices()
                .find_map(|(at, c)| {
                    let mut candidate = original.name.clone();
                    candidate.replace_range(at..at + c.len_utf8(), "");
                    (candidate == damaged.name).then_some(at)
                })
                .unwrap();
            // Flat sources deliberately have no parent identity answer. This
            // older noise check still inspects their visible name fragments.
            let kind = clean
                .answers
                .iter()
                .find(|a| a.tag_id == original.id && a.field == "machine")
                .unwrap();
            let equipment = world["equipment"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["concept"].as_str().unwrap() == kind.concept)
                .unwrap();
            let location = world["locations"][equipment["location"].as_str().unwrap()]
                .as_array()
                .unwrap();
            for (concept, place) in
                location
                    .iter()
                    .map(|c| (c.as_str().unwrap(), true))
                    .chain(std::iter::once((
                        equipment["name"].as_str().unwrap(),
                        false,
                    )))
            {
                let alias = style["words"][concept].as_str().unwrap();
                let start = original.name.find(alias).unwrap();
                if (start..start + alias.len()).contains(&removed) {
                    if place {
                        place_changed = true;
                    } else {
                        asset_changed = true;
                    }
                }
            }
        }
        assert!(
            place_changed && asset_changed,
            "typos must reach place and asset fragments for {}",
            style["id"]
        );
    }
}

#[test]
fn rieth_keeps_exact_owner_supplied_header_and_only_cited_draft_cells() {
    let root = default_root();
    let config = Config::load(&root).unwrap();
    let set = Set::load(&root.join("public/rieth"), &config.fields).unwrap();
    let names: Vec<_> = (1..=41)
        .map(|i| format!("xmeas_{i}"))
        .chain((1..=11).map(|i| format!("xmv_{i}")))
        .collect();
    assert_eq!(
        set.tags.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
        names
    );
    assert!(set.tags.iter().all(|t| t.id == t.name
        && t.path == "[]"
        && t.unit.is_empty()
        && t.parent_type.is_empty()));
    assert_eq!(set.answers.len(), 3);
    assert!(set.answers.iter().all(|a| a.review == "DRAFT"));
    let report = score(&root, &[root.join("public/rieth")], None, false).unwrap();
    assert_eq!(
        report.total,
        Counts {
            unsure: 3,
            ..Default::default()
        }
    );
    assert_eq!(report.unlabelled, 52 * config.fields.len() - 3);
    let source = fs::read_to_string(root.join("public/rieth/SOURCE.md")).unwrap();
    for evidence in [
        "12d1055b852763fac09ef36bd7c9612a800c8bf7b6f75f344d12119206f9e940",
        "24,678,017",
        "2026-11-11",
        "0080.pdf",
        "Table 2",
        "public domain",
    ] {
        assert!(source.contains(evidence));
    }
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
        original
            .replace("id = \"facility\"", "id = \"custom_place\"")
            .replace("source = \"campus\"", "source = \"geography\""),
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

#[test]
fn renamed_identities_score_the_shown_segment_in_the_correct_field() {
    let schema = mapping_schema();
    let fields = vec![
        Field {
            id: "place-a".into(),
            column: "area".into(),
            comparison: Comparison::Identity,
            source: Some("alpha".into()),
        },
        Field {
            id: "place-b".into(),
            column: "unit".into(),
            comparison: Comparison::Identity,
            source: Some("beta".into()),
        },
        Field {
            id: "object-name".into(),
            column: "equipment".into(),
            comparison: Comparison::Identity,
            source: Some("object".into()),
        },
    ];
    let shown = [" Bâtiment Nord ", "Baie 42", "Pompe Acide"];
    let set = Set {
        id: "renamed".into(),
        tags: vec![Tag {
            id: "tag".into(),
            style: "foreign".into(),
            name: "Reading".into(),
            path: serde_json::to_string(&shown).unwrap(),
            unit: String::new(),
            parent_type: String::new(),
        }],
        answers: fields
            .iter()
            .zip(shown)
            .map(|(f, text)| Answer {
                tag_id: "tag".into(),
                field: f.id.clone(),
                concept: text.into(),
                review: "GENERATED".into(),
            })
            .collect(),
    };
    let coverage = Coverage::from([(shown[0].into(), "canonical-name-that-is-not-shown".into())]);
    let correct: Predictions = fields
        .iter()
        .zip(shown)
        .map(|(f, text)| {
            (
                ("tag".into(), f.id.clone()),
                schema.normalized(&f.column, text),
            )
        })
        .collect();
    let report = score_predictions(
        &[set],
        &fields,
        std::slice::from_ref(&correct),
        &coverage,
        &schema,
        &visible_fixture(),
    )
    .unwrap();
    assert_eq!(
        report.total,
        Counts {
            right: 3,
            ..Default::default()
        }
    );
    let set = Set {
        id: "renamed".into(),
        tags: vec![Tag {
            id: "tag".into(),
            style: "foreign".into(),
            name: "Reading".into(),
            path: serde_json::to_string(&shown).unwrap(),
            unit: String::new(),
            parent_type: String::new(),
        }],
        answers: fields
            .iter()
            .zip(shown)
            .map(|(f, text)| Answer {
                tag_id: "tag".into(),
                field: f.id.clone(),
                concept: text.into(),
                review: "GENERATED".into(),
            })
            .collect(),
    };
    let mut wrong = correct;
    wrong.insert(("tag".into(), fields[0].id.clone()), shown[1].into());
    wrong.insert(("tag".into(), fields[1].id.clone()), shown[0].into());
    let report = score_predictions(
        &[set],
        &fields,
        &[wrong],
        &Coverage::new(),
        &schema,
        &visible_fixture(),
    )
    .unwrap();
    assert_eq!(
        report.total,
        Counts {
            right: 1,
            wrong: 2,
            ..Default::default()
        }
    );
    assert!(!report.gaps.iter().any(|g| g.kind == "concept"));
}

#[test]
fn shown_identity_answers_follow_mess_and_flat_parent_cells_are_unlabelled() {
    let root = default_root();
    let fields = Config::load(&root).unwrap().fields;
    let temp = tempfile::tempdir().unwrap();
    let sets = generate(&root, 17, &temp.path().join("mixed"), Some(3)).unwrap();
    for dir in sets {
        let set = Set::load(&dir, &fields).unwrap();
        let style: toml::Value = toml::from_str(
            &fs::read_to_string(
                root.join("styles")
                    .join(format!("{}.toml", set.tags[0].style)),
            )
            .unwrap(),
        )
        .unwrap();
        let flat = style["path"].as_array().unwrap().len() == 1;
        for tag in &set.tags {
            let path: Vec<String> = serde_json::from_str(&tag.path).unwrap();
            for field in fields
                .iter()
                .filter(|f| f.comparison == Comparison::Identity)
            {
                let answer = set
                    .answers
                    .iter()
                    .find(|a| a.tag_id == tag.id && a.field == field.id);
                if flat {
                    assert!(answer.is_none());
                } else {
                    let key = format!("{{{}}}", field.source.as_ref().unwrap());
                    let index = style["path"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .position(|part| part.as_str().unwrap() == key)
                        .unwrap();
                    assert_eq!(answer.unwrap().concept, path[index]);
                }
            }
        }
    }
    let temp_root = temp.path().join("bench");
    copy_tree(&root, &temp_root);
    let mut mess: toml::Value =
        toml::from_str(&fs::read_to_string(temp_root.join("mess.toml")).unwrap()).unwrap();
    for rate in ["typo", "missing_unit", "duplicate", "spare_diagnostic"] {
        mess[rate] = toml::Value::Float(0.0);
    }
    mess["abbreviation"] = toml::Value::Float(0.0);
    mess["second_language"] = toml::Value::Float(0.0);
    fs::write(temp_root.join("mess.toml"), toml::to_string(&mess).unwrap()).unwrap();
    let before = generate(&temp_root, 17, &temp.path().join("before"), Some(1)).unwrap();
    mess["abbreviation"] = toml::Value::Float(1.0);
    mess["second_language"] = toml::Value::Float(1.0);
    fs::write(temp_root.join("mess.toml"), toml::to_string(&mess).unwrap()).unwrap();
    let after = generate(&temp_root, 17, &temp.path().join("after"), Some(1)).unwrap();
    let mut changed = false;
    for (a, b) in before.iter().zip(&after) {
        assert_eq!(
            vocabulary_answers(a, &fields),
            vocabulary_answers(b, &fields)
        );
        let a = Set::load(a, &fields).unwrap();
        let b = Set::load(b, &fields).unwrap();
        changed |= a
            .answers
            .iter()
            .zip(&b.answers)
            .any(|(a, b)| a.field == b.field && a.concept != b.concept);
    }
    assert!(
        changed,
        "identity truth must follow shown aliases, not a world canonical name"
    );
}

#[test]
fn withheld_role_has_counts_but_no_tokens_or_concepts_in_gap_output() {
    let schema = mapping_schema();
    let fields = vec![Field {
        id: "measure".into(),
        column: "signal_property".into(),
        comparison: Comparison::Concept,
        source: None,
    }];
    let make = |id: &str, token: &str, concept: &str| Set {
        id: id.into(),
        tags: vec![Tag {
            id: "t".into(),
            style: id.into(),
            name: token.into(),
            path: "[]".into(),
            unit: String::new(),
            parent_type: String::new(),
        }],
        answers: vec![Answer {
            tag_id: "t".into(),
            field: "measure".into(),
            concept: concept.into(),
            review: "GENERATED".into(),
        }],
    };
    let sets = vec![
        make("visible-set", "PUBLICMARKER", "known-gap"),
        make("private-set", "OPAQUESECRET725", "private-concept"),
    ];
    let assignments = vec![
        Assignment {
            role: "examples".into(),
            gaps: true,
        },
        Assignment {
            role: "reserved".into(),
            gaps: false,
        },
    ];
    let report = score_predictions(
        &sets,
        &fields,
        &[Predictions::new(), Predictions::new()],
        &Coverage::new(),
        &schema,
        &assignments,
    )
    .unwrap();
    assert_eq!(
        report.roles["reserved"].total,
        Counts {
            unsure: 1,
            uncovered: 1,
            ..Default::default()
        }
    );
    assert_eq!(report.roles["reserved"].fields["measure"].unsure, 1);
    assert_eq!(report.roles["reserved"].sets["private-set"].unsure, 1);
    assert_eq!(report.roles["reserved"].styles["private-set"].unsure, 1);
    let output = gaps_text(&BTreeMap::from([("profile".into(), report)]));
    assert!(output.contains("publicmarker") && output.contains("known-gap"));
    assert!(!output.to_lowercase().contains("opaquesecret725"));
    assert!(!output.contains("private-concept"));
}

#[test]
fn adding_a_count_only_role_is_data_only_and_directory_policy_survives_missing_metadata() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("bench");
    copy_tree(&default_root(), &root);
    let extra = root.join("new-inputs");
    fs::create_dir_all(extra.join("world")).unwrap();
    fs::create_dir_all(extra.join("styles")).unwrap();
    let source = fs::read_to_string(root.join("world/process.toml"))
        .unwrap()
        .replace("process-world", "extra-world");
    fs::write(extra.join("world/new.toml"), source).unwrap();
    fs::copy(
        root.join("styles/rockwell.toml"),
        extra.join("styles/new.toml"),
    )
    .unwrap();
    let config_path = root.join("score.toml");
    let mut config = fs::read_to_string(&config_path).unwrap();
    config += "\n[roles.external_review]\ndirectory = \"new-inputs\"\nseed = 923\ngaps = false\n";
    fs::write(&config_path, config).unwrap();
    let config = Config::load(&root).unwrap();
    assert!(!config.roles["external_review"].public);
    let role = &config.roles["external_review"];
    let sets = generate_role(
        &root,
        "external_review",
        role.seed,
        &extra.join("generated"),
        Some(1),
    )
    .unwrap();
    let report = score(&root, &sets, None, true).unwrap();
    assert!(report.roles["external_review"].total.unsure > 0);
    assert!(report.gaps.is_empty());
    let directory = &sets[0];
    let metadata = directory.join("role.toml");
    fs::remove_file(&metadata).unwrap();
    let report = score(&root, &sets, None, true).unwrap();
    assert!(report.roles.contains_key("external_review"));
    assert!(report.gaps.is_empty());
    fs::write(metadata, format!("role = \"{}\"\n", config.default_role)).unwrap();
    assert!(
        score(&root, &sets, None, true).is_err(),
        "metadata cannot relabel a declared count-only directory as study"
    );
}

#[test]
fn accepted_study_totals_and_amended_draft_gate_hold_for_every_role_and_field() {
    let root = default_root();
    let config = Config::load(&root).unwrap();
    let reports: BTreeMap<String, kyubi_context_bench::Report> =
        serde_json::from_slice(&fs::read(root.join("baseline.json")).unwrap()).unwrap();
    let shipped = &reports["shipped"];
    let draft = &reports["draft"];
    let study = &config.default_role;
    let legacy = |role: &kyubi_context_bench::RoleCounts| {
        let sort = &role.fields["signal_sort"];
        let total = &role.total;
        Counts {
            right: total.right - sort.right,
            wrong: total.wrong - sort.wrong,
            unsure: total.unsure - sort.unsure,
            uncovered: total.uncovered - sort.uncovered,
        }
    };
    assert_eq!(
        legacy(&shipped.roles[study]),
        // Run time, voltage and frequency in the dictionary: 9 more right, 2 fewer wrong.
        // Status read as a state (ONT-001 synonym, Kyubi core vocabulary): 31 more right, no
        // more wrong; the generic words (value, mode, output, command) are never read from a
        // name.
        Counts {
            right: 2256,
            wrong: 164,
            unsure: 4380,
            uncovered: 844
        }
    );
    assert_eq!(
        legacy(&reports["empty"].roles[study]),
        Counts {
            right: 0,
            wrong: 0,
            unsure: 6800,
            uncovered: 3272
        }
    );
    for role in config.roles.keys() {
        let base = &shipped.roles[role];
        let candidate = &draft.roles[role];
        assert!(
            candidate.total.wrong <= base.total.wrong,
            "wrong increased for role {role}"
        );
        let mut fields_with_more_wrong = 0;
        for (field, counts) in &base.fields {
            let current = &candidate.fields[field];
            if current.wrong > counts.wrong {
                fields_with_more_wrong += 1;
                assert_eq!(
                    current.wrong - counts.wrong,
                    1,
                    "more than the approved single-error allowance for role {role} field {field}"
                );
            }
            if role == study {
                assert!(
                    current.right >= counts.right,
                    "study right regressed for field {field}"
                );
            }
        }
        assert!(
            fields_with_more_wrong <= 1,
            "wrong increased in multiple fields for role {role}"
        );
        for field in ["machine", "quantity"] {
            assert!(
                candidate.fields[field].right > base.fields[field].right,
                "required right gain absent for role {role} field {field}"
            );
        }
    }
}

#[test]
fn draft_place_recognition_preserves_shipped_strategies_and_appends_only_literal_words() {
    let root = default_root();
    let directory = root.join("../naming");
    let base: toml::Value =
        toml::from_str(&fs::read_to_string(directory.join("industrial.toml")).unwrap()).unwrap();
    let draft: toml::Value =
        toml::from_str(&fs::read_to_string(directory.join("draft-013.toml")).unwrap()).unwrap();
    for extension in draft["fields"].as_array().unwrap() {
        let original = base["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == extension["name"])
            .unwrap();
        for (key, value) in original.as_table().unwrap() {
            if key != "patterns" {
                assert_eq!(&extension[key], value, "shipped strategy changed for {key}");
            }
        }
        let prior = original["patterns"].as_array().unwrap();
        let combined = extension["patterns"].as_array().unwrap();
        assert!(combined.starts_with(prior));
        assert!(
            combined[prior.len()..].iter().all(|v| v
                .as_str()
                .unwrap()
                .chars()
                .all(char::is_alphabetic))
        );
    }
}
