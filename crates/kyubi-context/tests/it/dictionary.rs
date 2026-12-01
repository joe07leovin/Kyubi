//! The selected dictionary is the same input to hints, checks and the resolver.
#![allow(clippy::unwrap_used)]
use kyubi_context::{
    dictionary_pack::{ConceptGroup, Dictionary, WordSource},
    mapping_evidence::check_equipment_rules,
    mapping_ontology::{Ontology, Term, Unit},
    mapping_rules::RawMappingRow,
};
use kyubi_context_contract::context::{ContextResolver, ExpectationEffect, Knowledge};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::{NonZeroU32, NonZeroUsize},
    path::Path,
};
const SAMPLE: &str = include_str!("../../../../context/dictionary/ont-001.toml");
fn dictionary_fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let languages = dir.path().join("languages");
    std::fs::create_dir(&languages).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/dictionary/languages/en.toml"),
        languages.join("en.toml"),
    )
    .unwrap();
    dir
}

fn budget() -> NonZeroUsize {
    NonZeroUsize::new(1_048_576).unwrap()
}
fn sample() -> Dictionary {
    Dictionary::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/dictionary"),
        &["ONT-001".into()],
        budget(),
    )
    .unwrap()
}
#[test]
fn language_files_reject_direction_controls_and_invalid_utf8() {
    let folder = dictionary_fixture();
    std::fs::write(folder.path().join("ont-001.toml"), SAMPLE).unwrap();
    let path = folder.path().join("languages/en.toml");
    let original = std::fs::read_to_string(&path).unwrap();
    let anchor = "label = \"Access nozzle\"";
    assert!(original.contains(anchor));
    for control in ['\u{061c}', '\u{200f}', '\u{202e}', '\u{2066}'] {
        std::fs::write(
            &path,
            original.replace(anchor, &format!("label = \"A{control}B\"")),
        )
        .unwrap();
        assert!(Dictionary::load(folder.path(), &["ONT-001".into()], budget()).is_err());
    }
    let mut invalid = original.into_bytes();
    invalid.push(0xff);
    std::fs::write(&path, invalid).unwrap();
    assert!(Dictionary::load(folder.path(), &["ONT-001".into()], budget()).is_err());
}

#[test]
fn language_name_parts_resolve_published_labels_and_synonyms_in_the_selected_language() {
    let mut dictionary = sample();
    let id = dictionary
        .concept_ids
        .id(ConceptGroup::EquipmentClass, "centrifugal-pump")
        .unwrap();
    assert!(dictionary.concepts_for_word("de", "Kreiselpumpe").is_none());
    let candidate = dictionary.wording("de", id).unwrap();
    dictionary.set_accepted_words(
        "de",
        [(
            id,
            candidate.label.clone(),
            candidate.synonyms.clone(),
            WordSource::Signed,
        )],
    );
    for (tag, part) in [
        ("de", "KREISELPUMPE"),
        ("de", "zentrifugalpumpe"),
        ("en", "centrifugal_pump"),
    ] {
        assert!(
            dictionary
                .concepts_for_word(tag, part)
                .is_some_and(|ids| ids.contains(&id))
        );
    }
    assert!(dictionary.concepts_for_word("en", "Kreiselpumpe").is_none());
    let source = ["en".to_owned(), "de".to_owned()];
    let (language, matches) = dictionary.source_word(&source, "Kreiselpumpe").unwrap();
    assert_eq!(language, "de");
    assert!(matches.contains(&id));
    let (total, hits) =
        dictionary.language_shares(["Kreiselpumpe", "Zentrifugalpumpe", "unlisted-part", " "]);
    assert_eq!(total, 3);
    assert_eq!(hits["de"], 2);
    assert_eq!(hits["en"], 0);
}

#[test]
fn output_labels_follow_configured_order_and_only_use_accepted_translations() {
    use kyubi_context_contract::LabelSource::{Alias, Dictionary, Output, Site};
    let mut dictionary = sample();
    let id = dictionary
        .concept_ids
        .id(ConceptGroup::EquipmentClass, "centrifugal-pump")
        .unwrap();
    let order = [Output, Site, Dictionary, Alias];
    assert_eq!(
        dictionary.label(id, Some("pt"), Some("en"), &order),
        Some(("Centrifugal pump", Site))
    );
    let candidate = dictionary.wording("pt", id).unwrap();
    dictionary.set_accepted_words(
        "pt",
        [(
            id,
            candidate.label.clone(),
            candidate.synonyms.clone(),
            WordSource::Signed,
        )],
    );
    assert_eq!(
        dictionary.label(id, Some("pt"), Some("en"), &order),
        Some(("Bomba centrífuga", Output))
    );
    assert_eq!(
        dictionary.label(id, None, None, &order),
        Some(("Centrifugal pump", Dictionary))
    );
    assert_eq!(
        dictionary.label(id, Some("pt"), None, &[Alias, Output]),
        Some(("centrifugal-pump", Alias))
    );
}

#[test]
fn language_coverage_counts_missing_concepts_and_separates_candidates() {
    let dictionary = sample();
    let coverage = dictionary.language_coverage();
    let core: serde_json::Value =
        serde_json::from_str(include_str!("../../../../ontology/ont-001.json")).unwrap();
    let classes = core["equipment_classes"].as_array().unwrap().len();
    let english = coverage["en"][&ConceptGroup::EquipmentClass];
    let german = coverage["de"][&ConceptGroup::EquipmentClass];
    assert_eq!(
        (english.total, english.accepted, english.proposed),
        (classes, classes, 0)
    );
    assert_eq!((german.total, german.accepted), (classes, 0));
    assert!(german.proposed > 0 && german.proposed < classes);
}

#[test]
fn a_publications_own_word_names_its_concept_by_number_and_never_by_a_label() {
    let d = sample();
    let class = ConceptGroup::EquipmentClass;
    let tank = d.concept_ids.id(class, "tank").unwrap();
    assert_eq!(d.concept_named_by("DEXPI", "Tank"), Some((tank, class)));
    // The publication's name is matched without regard to letter case; its word is exact.
    assert_eq!(d.concept_named_by("dexpi", "Tank"), Some((tank, class)));
    assert_eq!(d.concept_named_by("dexpi", "tank"), None);
    // Every module of the standard resolves the same way: pipes, instruments, valves.
    for word in [
        "PipingNetworkSegment",
        "ProcessInstrumentationFunction",
        "OperatedValve",
    ] {
        assert!(d.concept_named_by("dexpi", word).is_some(), "{word}");
    }
    // Another publication's identifier finds its own concept, in its own group.
    assert_eq!(
        d.concept_named_by("qudt", "DEG_C").map(|found| found.1),
        Some(ConceptGroup::Unit)
    );
    // Not this publication's word, a word it never published, and nothing at all.
    assert_eq!(d.concept_named_by("qudt", "Tank"), None);
    assert_eq!(d.concept_named_by("dexpi", "CustomSeparator"), None);
    assert_eq!(d.concept_named_by("dexpi", ""), None);
    assert_eq!(
        Dictionary::default().concept_named_by("dexpi", "Tank"),
        None
    );
}

#[test]
fn a_link_kind_is_a_concept_with_a_number_and_a_wording_each_way() {
    let d = sample();
    let link = ConceptGroup::LinkKind;
    let feeds = d.concept_ids.id(link, "feeds").unwrap();
    let wording = d.base_wording(feeds).unwrap();
    assert_eq!(
        (wording.label.as_str(), wording.back.as_deref()),
        ("feeds", Some("fed by"))
    );
    // The key the schema packs and sealed links use is kept as the alias of the number.
    let attached = d.concept_ids.id(link, "attached_to").unwrap();
    assert_eq!(d.concept_ids.name(attached), Some((link, "attached_to")));
    assert_eq!(d.base_wording(attached).unwrap().label, "attached to");
    // The standard's own declarations name the link: both ends of a connection mean "feeds".
    for end in ["PipingConnection.SourceItem", "PipingConnection.TargetItem"] {
        assert_eq!(
            d.concept_named_by("dexpi", end),
            Some((feeds, link)),
            "{end}"
        );
    }
    // A last part two concepts share decides nothing until more of the identifier is given.
    assert_eq!(d.concept_named_by("dexpi", "SensingLocation"), None);
    assert_eq!(
        d.concept_named_by("dexpi", "ProcessSignalGeneratingFunction.SensingLocation"),
        Some((attached, link))
    );
    // Part of a word is not the word.
    assert_eq!(d.concept_named_by("dexpi", "Item"), None);
    // No wording of any other concept carries a way back.
    let tank = d
        .concept_ids
        .id(ConceptGroup::EquipmentClass, "tank")
        .unwrap();
    assert_eq!(d.base_wording(tank).unwrap().back, None);
}

#[test]
fn every_core_number_resolves_to_its_existing_name_and_back() {
    let canonical: serde_json::Value =
        serde_json::from_str(include_str!("../../../../ontology/ont-001.json")).unwrap();
    let ids = sample().concept_ids;
    for (group, table, key) in [
        (ConceptGroup::EquipmentClass, "equipment_classes", "name"),
        (ConceptGroup::SignalProperty, "signal_properties", "name"),
        (ConceptGroup::Unit, "units", "code"),
    ] {
        for entry in canonical[table].as_array().unwrap() {
            let id: NonZeroU32 = serde_json::from_value(entry["id"].clone()).unwrap();
            let name = entry[key].as_str().unwrap();
            assert_eq!(ids.name(id), Some((group, name)));
            assert_eq!(ids.id(group, name), Some(id));
        }
    }
}

#[test]
fn selected_base_language_supplies_synonyms_and_must_fit_the_dictionary_budget() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    let language = dir.path().join("languages/en.toml");
    let text = std::fs::read_to_string(&language).unwrap();
    let edited = text.replace("\"tnk\"", "\"test-tank-alias\"");
    assert_ne!(edited, text);
    std::fs::write(&language, &edited).unwrap();
    let ids = ["ONT-001".into()];
    let dictionary = Dictionary::load(dir.path(), &ids, budget()).unwrap();
    let tank = dictionary
        .ontology
        .classes()
        .iter()
        .find(|term| term.name == "tank")
        .unwrap();
    assert!(tank.synonyms.iter().any(|word| word == "test-tank-alias"));
    assert!(
        !tank
            .synonyms
            .iter()
            .any(|word| word.eq_ignore_ascii_case("tank"))
    );
    assert!(!tank.synonyms.iter().any(|word| word == "tnk"));
    let short = NonZeroUsize::new(SAMPLE.len() + edited.len() - 1).unwrap();
    assert!(Dictionary::load(dir.path(), &ids, short).is_err());
    std::fs::remove_file(language).unwrap();
    assert!(
        Dictionary::load(dir.path(), &ids, budget())
            .unwrap_err()
            .contains("en.toml")
    );
}

/// A term's content (name, synonyms, role, letter, parent, rules, parts): the same term from a
/// pack with language files and from an older pack without them. The language's matching rule
/// (how names are folded before comparing) is not content: an older pack keeps its
/// case-insensitive matching by design (`Term::word_key`).
fn content(terms: &[Term]) -> Vec<Term> {
    terms
        .iter()
        .map(|t| {
            let mut plain = Term::new(&t.name).with_synonyms(t.synonyms.clone());
            plain.semantic_role.clone_from(&t.semantic_role);
            plain.isa_letter = t.isa_letter;
            plain.parent.clone_from(&t.parent);
            plain.must_have.clone_from(&t.must_have);
            plain.can_have.clone_from(&t.can_have);
            plain.cannot_have.clone_from(&t.cannot_have);
            plain.parts.clone_from(&t.parts);
            plain.generic = t.generic;
            plain
        })
        .collect()
}

#[test]
fn legacy_pack_loads_and_duplicate_numeric_identity_is_refused() {
    let mut pack: toml::Value = toml::from_str(SAMPLE).unwrap();
    let canonical: serde_json::Value =
        serde_json::from_str(include_str!("../../../../ontology/ont-001.json")).unwrap();
    for key in ["language_folder", "base_language"] {
        pack.as_table_mut().unwrap().remove(key);
    }
    // The format from before numbers: links as sentences and hints by name.
    let names: std::collections::BTreeMap<i64, String> = ["equipment_classes", "signal_properties"]
        .into_iter()
        .flat_map(|table| pack[table].as_array().unwrap().iter())
        .map(|e| {
            (
                e["id"].as_integer().unwrap(),
                e["name"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let name = |v: &toml::Value| names[&v.as_integer().unwrap()].clone();
    let mut sentences = Vec::new();
    for table in ["equipment_classes", "signal_properties"] {
        for entry in pack[table].as_array_mut().unwrap() {
            let entry = entry.as_table_mut().unwrap();
            let kind = entry["name"].as_str().unwrap().to_owned();
            for (field, verb) in [
                ("broader", "is a"),
                ("must_have", "must have"),
                ("can_have", "can have"),
                ("cannot_have", "must not have"),
                ("parts", "has part"),
            ] {
                match entry.remove(field) {
                    Some(toml::Value::Array(targets)) => sentences.extend(
                        targets
                            .iter()
                            .map(|t| toml::Value::from(format!("{kind} {verb} {}", name(t)))),
                    ),
                    Some(target) => {
                        sentences.push(format!("{kind} {verb} {}", name(&target)).into())
                    }
                    None => {}
                }
            }
            // Hints from public sources exist only by number: the comparison leaves them out.
            entry.remove("advisory");
        }
    }
    pack.as_table_mut()
        .unwrap()
        .insert("sentences".into(), toml::Value::Array(sentences));
    for table in ["equipment_classes", "signal_properties", "units"] {
        for entry in pack[table].as_array_mut().unwrap() {
            let id = entry
                .as_table_mut()
                .unwrap()
                .remove("id")
                .unwrap()
                .as_integer()
                .unwrap();
            let old = canonical[table]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"].as_i64() == Some(id))
                .unwrap();
            if let Some(words) = old["synonyms"].as_array() {
                entry.as_table_mut().unwrap().insert(
                    "synonyms".into(),
                    toml::Value::Array(words.iter().map(|s| s.as_str().unwrap().into()).collect()),
                );
            }
        }
    }
    let dir = dictionary_fixture();
    let path = dir.path().join("pack.toml");
    let load = || Dictionary::load(dir.path(), &["ONT-001".into()], budget());
    let mut numbered: toml::Value = toml::from_str(SAMPLE).unwrap();
    for table in ["equipment_classes", "signal_properties"] {
        for entry in numbered[table].as_array_mut().unwrap() {
            entry.as_table_mut().unwrap().remove("advisory");
        }
    }
    std::fs::write(&path, toml::to_string(&numbered).unwrap()).unwrap();
    let original = load().unwrap();
    std::fs::remove_file(dir.path().join("languages/en.toml")).unwrap();
    std::fs::remove_dir(dir.path().join("languages")).unwrap();
    std::fs::write(&path, toml::to_string(&pack).unwrap()).unwrap();
    let legacy = load().unwrap().ontology;
    assert_eq!(
        content(legacy.classes()),
        content(original.ontology.classes())
    );
    assert_eq!(
        content(legacy.properties()),
        content(original.ontology.properties())
    );
    assert_eq!(legacy.units(), original.ontology.units());
    for table in ["equipment_classes", "units"] {
        pack[table].as_array_mut().unwrap()[0]
            .as_table_mut()
            .unwrap()
            .insert("id".into(), 1.into());
    }
    std::fs::write(path, toml::to_string(&pack).unwrap()).unwrap();
    assert!(load().unwrap_err().contains("concept ID 1 already belongs"));
}

#[test]
fn seed_hints_do_not_create_schema_constraints() {
    let d = sample();
    let o = &d.ontology;
    assert!(o.is_a("centrifugal-pump", "pump"));
    assert_eq!(
        o.suggest_class(Some("CentrifugalPumpType"), "").as_deref(),
        Some("centrifugal-pump")
    );
    assert_eq!(
        o.suggest_class(None, "pressurized container").as_deref(),
        Some("pressure-vessel")
    );
    assert_eq!(
        o.suggest_property(None, "AmbientTemperature").as_deref(),
        Some("ambient-temperature")
    );
    assert!(
        o.effective_rules("pump")
            .can_have
            .iter()
            .any(|r| r.measure == "density")
    );
    assert!(o.parts("chamber-owner").contains(&"chamber".to_owned()));
    assert!(o.relationships("centrifugal-pump").is_empty());
    assert!(o.relationships("chamber-owner").is_empty());
    assert!(o.expected("pump").is_empty());
}

fn child(sentence: &str) -> String {
    let mut value: toml::Value = toml::from_str(SAMPLE).unwrap();
    for key in [
        "equipment_classes",
        "signal_properties",
        "units",
        "sorts",
        "base_language",
        "language_folder",
    ] {
        value.as_table_mut().unwrap().remove(key);
    }
    value["id"] = "company".into();
    value
        .as_table_mut()
        .unwrap()
        .insert("extends".into(), toml::Value::Array(vec!["ONT-001".into()]));
    value.as_table_mut().unwrap().insert(
        "sentences".into(),
        toml::Value::Array(vec![sentence.into()]),
    );
    toml::to_string(&value).unwrap()
}
#[test]
fn sample_preserves_every_legacy_term_rule_and_mapping_warning() {
    let old: serde_json::Value =
        serde_json::from_str(include_str!("../../../../ontology/ont-001.json")).unwrap();
    let terms = |name: &str| {
        old[name]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                let words = |key: &str| {
                    t[key]
                        .as_array()
                        .map(|a| a.iter().map(|s| s.as_str().unwrap().to_owned()).collect())
                        .unwrap_or_default()
                };
                let mut term =
                    Term::new(t["name"].as_str().unwrap()).with_synonyms(words("synonyms"));
                term.parent = t["parent"].as_str().map(str::to_owned);
                term.isa_letter = t["isa_letter"].as_str().and_then(|s| s.chars().next());
                term.generic = t["generic"].as_bool().unwrap_or(false);
                term.must_have = words("must_have");
                term.can_have = words("can_have");
                term.cannot_have = words("cannot_have");
                term.parts = words("parts");
                term
            })
            .collect()
    };
    let units = old["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| Unit {
            code: u["code"].as_str().unwrap().into(),
            display: u["display"].as_str().unwrap().into(),
            measures: u["measures"].as_str().map(str::to_owned),
        })
        .collect();
    let legacy = Ontology::new(
        terms("equipment_classes"),
        terms("signal_properties"),
        units,
    );
    let loaded = sample();
    assert_eq!(
        content(loaded.ontology.classes()),
        content(legacy.classes())
    );
    // ONT-001 adds a role to each property. All fields from the legacy model must still match.
    let mut properties = loaded.ontology.properties().to_vec();
    for property in &mut properties {
        let role = property.semantic_role.take().unwrap();
        if property.name == "level" {
            assert_eq!(role, "measure");
        }
    }
    assert_eq!(content(&properties), content(legacy.properties()));
    assert_eq!(loaded.ontology.units(), legacy.units());
    for kind in legacy.classes() {
        for measure in
            std::iter::once("").chain(legacy.properties().iter().map(|p| p.name.as_str()))
        {
            let rows = [RawMappingRow {
                device: "fixture".into(),
                equipment: "one".into(),
                equipment_class: kind.name.clone(),
                signal_property: measure.into(),
                ..Default::default()
            }];
            assert_eq!(
                check_equipment_rules(&loaded.ontology, &rows),
                check_equipment_rules(&legacy, &rows)
            );
        }
    }
}
#[test]
fn layered_contradiction_names_both_sentences_and_files() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    std::fs::write(
        dir.path().join("company.toml"),
        child("tank must not have level"),
    )
    .unwrap();
    let error =
        Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap_err();
    for expected in [
        "base.toml",
        "company.toml",
        "tank must have level",
        "tank must not have level",
    ] {
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn contradictory_inheritance_preserves_both_source_statements() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    std::fs::write(dir.path().join("company.toml"), child("vessel is a tank")).unwrap();
    let cause =
        Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap_err();
    for text in [
        "base.toml",
        "company.toml",
        "tank is a vessel",
        "vessel is a tank",
    ] {
        assert!(cause.contains(text), "{cause}");
    }
}
#[test]
fn same_grammar_supports_another_language_and_conditional_alternatives() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    let text =
        child("pump must have one of flow as reading or pressure as reading if it has state")
            .replace("must have", "doit avoir")
            .replace("if it has", "si present")
            .replace("one of", "un parmi")
            .replace("\"or\"", "\"ou\"")
            .replace("reading or pressure", "reading ou pressure");
    std::fs::write(dir.path().join("company.toml"), text).unwrap();
    let d = Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap();
    let rule = d
        .ontology
        .expected("pump")
        .into_iter()
        .find(|r| r.effect == ExpectationEffect::Required)
        .unwrap();
    assert_eq!(rule.alternatives.len(), 2);
    assert_eq!(rule.condition.as_deref(), Some("state"));
    assert!(
        rule.alternatives
            .iter()
            .all(|s| s.sort.as_deref() == Some("reading"))
    );
}
#[test]
fn empty_selection_does_not_read_a_directory_or_invent_knowledge() {
    let d = Dictionary::load(Path::new("does-not-exist"), &[], budget()).unwrap();
    assert!(d.ontology.expected("tank").is_empty());
    assert_eq!(
        d.ontology.point(&BTreeMap::new(), &BTreeSet::new()).sort,
        Knowledge::Unsure
    );
}
#[test]
fn sort_requires_its_own_confirmation_and_recognized_value() {
    let d = sample();
    let mut fields = BTreeMap::from([
        ("equipment_class".into(), "tank".into()),
        ("signal_property".into(), "level".into()),
        ("signal_sort".into(), "setpoint".into()),
    ]);
    let mut confirmed = BTreeSet::from(["equipment_class".into(), "signal_property".into()]);
    assert!(
        d.ontology
            .point(&fields, &confirmed)
            .measure
            .value()
            .is_some()
    );
    assert!(d.ontology.point(&fields, &confirmed).sort.value().is_none());
    confirmed.insert("signal_sort".into());
    assert_eq!(
        d.ontology
            .point(&fields, &confirmed)
            .sort
            .value()
            .map(String::as_str),
        Some("setpoint")
    );
    fields.insert("signal_sort".into(), "unknown".into());
    assert!(d.ontology.point(&fields, &confirmed).sort.value().is_none());
}
#[test]
fn naming_distinguishes_measure_and_sort_without_a_default_sort() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context");
    let engine = kyubi_context::schema_pack::Catalog::load(&root.join("schema"), budget())
        .unwrap()
        .select(&kyubi_context::schema_pack::Selection {
            packs: vec!["isa95".into()],
            ..Default::default()
        })
        .unwrap()
        .with_naming(
            kyubi_context::naming_pack::Naming::load(
                &root.join("naming"),
                &["industrial".into()],
                budget(),
            )
            .unwrap(),
        );
    let schema = engine.mapping_schema().unwrap();
    let d = sample();
    let known = kyubi_context::mapping_prefill::Known::default();
    let guesser = kyubi_context::mapping_prefill::Prefill::new(&d.ontology, &[], &known, &schema);
    for (name, expected) in [
        ("TK201_LVL_SP", "setpoint"),
        ("TK201_LVL_PV", "reading"),
        ("TK201_LVL", ""),
    ] {
        let guess = guesser.guess(&[name], name, None, Default::default());
        assert_eq!(
            guess.cells.get("signal_property").map(String::as_str),
            Some("level")
        );
        assert_eq!(
            guess
                .cells
                .get("signal_sort")
                .map(String::as_str)
                .unwrap_or(""),
            expected
        );
    }
}

#[test]
fn controller_and_transmitter_without_sort_words_remain_unsure() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context");
    let engine = kyubi_context::schema_pack::Catalog::load(&root.join("schema"), budget())
        .unwrap()
        .select(&kyubi_context::schema_pack::Selection {
            packs: vec!["isa95".into()],
            ..Default::default()
        })
        .unwrap()
        .with_naming(
            kyubi_context::naming_pack::Naming::load(
                &root.join("naming"),
                &["industrial".into(), "draft-013".into()],
                budget(),
            )
            .unwrap(),
        );
    let schema = engine.mapping_schema().unwrap();
    let d = sample();
    let known = kyubi_context::mapping_prefill::Known::default();
    let guesser = kyubi_context::mapping_prefill::Prefill::new(&d.ontology, &[], &known, &schema);
    for name in [
        "Plant_FIC-101",
        "Plant_LT-201",
        "Plant_TIC-301",
        "Plant_PT-401",
    ] {
        let guess = guesser.guess(&[name], name, None, Default::default());
        assert!(
            guess.cells.get("signal_sort").is_none_or(String::is_empty),
            "{name}"
        );
    }
}

#[test]
fn mapping_checks_conditions_alternatives_and_confirmed_sort_through_the_port() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    std::fs::write(
        dir.path().join("company.toml"),
        child("pump must have one of flow as reading or pressure as reading if it has state"),
    )
    .unwrap();
    let d = Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap();
    let point = |measure: &str, sort: &str| {
        RawMappingRow {
            device: "fixture".into(),
            equipment: "one".into(),
            equipment_class: "pump".into(),
            signal_property: measure.into(),
            status: "confirmed".into(),
            ..Default::default()
        }
        .with_cells([("signal_sort", sort.into())])
    };
    assert!(check_equipment_rules(&d.ontology, &[point("flow", "setpoint")]).is_empty());
    assert_eq!(
        check_equipment_rules(
            &d.ontology,
            &[point("state", ""), point("flow", "setpoint")]
        )
        .len(),
        1
    );
    assert!(
        check_equipment_rules(&d.ontology, &[point("state", ""), point("flow", "reading")])
            .is_empty()
    );
    let mut unsure = point("flow", "reading");
    unsure.guessed = "signal_sort=reading".into();
    assert_eq!(
        check_equipment_rules(&d.ontology, &[point("state", ""), unsure]).len(),
        1
    );
}

#[test]
fn company_columns_reach_the_same_checker_without_fixed_field_names() {
    let dir = dictionary_fixture();
    std::fs::write(
        dir.path().join("sample.toml"),
        SAMPLE
            .replace("kind = \"equipment_class\"", "kind = \"machine_kind\"")
            .replace("measure = \"signal_property\"", "measure = \"quantity\""),
    )
    .unwrap();
    let d = Dictionary::load(dir.path(), &["ONT-001".into()], budget()).unwrap();
    let row = RawMappingRow {
        device: "fixture".into(),
        equipment: "one".into(),
        ..Default::default()
    }
    .with_cells([
        ("machine_kind", "tank".into()),
        ("quantity", "temperature".into()),
    ]);
    let findings = check_equipment_rules(&d.ontology, &[row]);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].measure, "level");
}

#[test]
fn context_rows_use_confirmed_dictionary_meanings_and_leave_guesses_unknown() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context");
    let engine = kyubi_context::schema_pack::Catalog::load(&root.join("schema"), budget())
        .unwrap()
        .select(&kyubi_context::schema_pack::Selection {
            packs: vec!["isa95".into()],
            ..Default::default()
        })
        .unwrap()
        .with_dictionary(sample())
        .unwrap();
    let mut row = RawMappingRow {
        device: "fixture".into(),
        address: "raw".into(),
        status: "confirmed".into(),
        uom_ucum: "Cel".into(),
        equipment_class: "tank".into(),
        signal_property: "temperature".into(),
        ..Default::default()
    };
    for level in engine.pack.levels.as_deref().unwrap_or_default() {
        row.set_cell(level.field.as_ref().unwrap_or(&level.id), "value".into());
    }
    let channel = kyubi_core::SourceChannel {
        device: kyubi_core::DeviceId::new("fixture").unwrap(),
        adapter: "fixture".into(),
        address: kyubi_core::ChannelAddress::new("raw").unwrap(),
        encoding: kyubi_core::PayloadEncoding::Bytes,
    };
    let build = |row| {
        kyubi_context::context_mapping::snapshot(
            &engine,
            std::slice::from_ref(&channel),
            &[row],
            "approved".into(),
            1000,
        )
        .unwrap()
    };
    let known = build(row.clone());
    assert_eq!(
        known
            .things
            .iter()
            .find(|t| t.entity == "point")
            .unwrap()
            .fields["measure"]
            .as_deref(),
        Some("temperature")
    );
    assert_eq!(
        known
            .things
            .iter()
            .find(|t| t.entity == "point")
            .unwrap()
            .fields["unit"]
            .as_deref(),
        Some("Cel")
    );
    assert!(
        known
            .things
            .iter()
            .any(|a| a.fields.get("kind").and_then(Option::as_deref) == Some("tank"))
    );
    row.guessed = "signal_property=temperature".into();
    assert!(
        build(row.clone())
            .things
            .iter()
            .find(|t| t.entity == "point")
            .unwrap()
            .fields["measure"]
            .is_none()
    );
    row.status = "suggested".into();
    assert!(build(row).things.is_empty());
}

fn counted(sentence: &str) -> String {
    let mut value: toml::Value = toml::from_str(&child(sentence)).unwrap();
    value["grammar"].as_table_mut().unwrap().insert(
        "cardinalities".into(),
        toml::from_str::<toml::Value>("[exactly_one]\nmin = 1\nmax = 1\n[at_least_two]\nmin = 2\n")
            .unwrap(),
    );
    toml::to_string(&value).unwrap()
}

#[test]
fn pack_declared_counts_reach_resolver_and_mapping_checks() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    std::fs::write(
        dir.path().join("company.toml"),
        counted("pump must have exactly_one flow"),
    )
    .unwrap();
    let dictionary =
        Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap();
    let rules = dictionary.ontology.expected("pump");
    let count = rules.iter().find_map(|rule| rule.cardinality).unwrap();
    assert_eq!(count.min, 1);
    assert_eq!(count.max, Some(1));
    let point = RawMappingRow {
        device: "fixture".into(),
        equipment: "one".into(),
        equipment_class: "pump".into(),
        signal_property: "flow".into(),
        status: "confirmed".into(),
        ..Default::default()
    };
    assert!(check_equipment_rules(&dictionary.ontology, std::slice::from_ref(&point)).is_empty());
    assert_eq!(
        check_equipment_rules(&dictionary.ontology, &[point.clone(), point]).len(),
        1
    );
}

#[test]
fn inherited_incompatible_counts_name_both_sentences() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    let mut value: toml::Value =
        toml::from_str(&counted("vessel must have exactly_one flow")).unwrap();
    value["sentences"]
        .as_array_mut()
        .unwrap()
        .push("tank must have at_least_two flow".into());
    std::fs::write(
        dir.path().join("company.toml"),
        toml::to_string(&value).unwrap(),
    )
    .unwrap();
    let cause =
        Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap_err();
    assert!(
        cause.contains("vessel must have exactly_one flow"),
        "{cause}"
    );
    assert!(
        cause.contains("tank must have at_least_two flow"),
        "{cause}"
    );
}

#[test]
fn malformed_count_bounds_are_refused() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    std::fs::write(
        dir.path().join("company.toml"),
        counted("pump must have exactly_one flow").replace("max = 1", "max = 0"),
    )
    .unwrap();
    let cause =
        Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap_err();
    assert!(cause.contains("invalid cardinality"), "{cause}");
}

#[test]
fn exclusion_counts_alternatives_not_repeated_members() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    std::fs::write(
        dir.path().join("company.toml"),
        child("pump must not have both flow and pressure"),
    )
    .unwrap();
    let d = Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap();
    let point = |measure: &str| RawMappingRow {
        device: "fixture".into(),
        equipment: "one".into(),
        equipment_class: "pump".into(),
        signal_property: measure.into(),
        status: "confirmed".into(),
        ..Default::default()
    };
    assert!(check_equipment_rules(&d.ontology, &[point("flow"), point("flow")]).is_empty());
    assert_eq!(
        check_equipment_rules(&d.ontology, &[point("flow"), point("pressure")]).len(),
        1
    );
}

#[test]
fn inherited_exclusion_cannot_be_overridden_by_required_members() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    let mut value: toml::Value =
        toml::from_str(&child("vessel must not have both flow and pressure")).unwrap();
    value["sentences"].as_array_mut().unwrap().extend([
        "tank must have flow".into(),
        "tank must have pressure".into(),
    ]);
    std::fs::write(
        dir.path().join("company.toml"),
        toml::to_string(&value).unwrap(),
    )
    .unwrap();
    let cause =
        Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap_err();
    for sentence in [
        "vessel must not have both flow and pressure",
        "tank must have flow",
        "tank must have pressure",
    ] {
        assert!(cause.contains(sentence), "{cause}");
    }
}

#[test]
fn structural_rules_and_counts_are_available_through_the_resolver() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    std::fs::write(
        dir.path().join("company.toml"),
        child("vessel has part one pump"),
    )
    .unwrap();
    let d = Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap();
    let port: &dyn ContextResolver = &d.ontology;
    let rules = port.relationships("tank");
    assert!(rules.iter().any(|rule| rule.target == "vessel"
        && rule.relationship == kyubi_context_contract::context::RelationshipKind::Inherits));
    let part = rules.iter().find(|rule| rule.target == "pump").unwrap();
    assert_eq!(part.cardinality.unwrap().max, Some(1));
    assert_eq!(part.sentence, "vessel has part one pump");
    assert!(
        Dictionary::default()
            .ontology
            .relationships("unknown")
            .is_empty()
    );
}

#[test]
fn prohibited_confirmed_context_is_refused_before_projection() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    std::fs::write(
        dir.path().join("company.toml"),
        child("pump must not have both flow and pressure"),
    )
    .unwrap();
    let dictionary =
        Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context");
    let engine = kyubi_context::schema_pack::Catalog::load(&root.join("schema"), budget())
        .unwrap()
        .select(&kyubi_context::schema_pack::Selection {
            packs: vec!["isa95".into()],
            ..Default::default()
        })
        .unwrap()
        .with_dictionary(dictionary)
        .unwrap();
    let rows: Vec<_> = ["flow", "pressure"]
        .into_iter()
        .map(|measure| RawMappingRow {
            device: "fixture".into(),
            equipment: "one".into(),
            equipment_class: "pump".into(),
            address: measure.into(),
            signal_property: measure.into(),
            status: "confirmed".into(),
            ..Default::default()
        })
        .collect();
    let cause =
        kyubi_context::context_mapping::snapshot(&engine, &[], &rows, "approved".into(), 1000)
            .unwrap_err();
    assert!(cause.contains("violates dictionary constraints"), "{cause}");
    assert!(cause.contains("flow | pressure"), "{cause}");
}

#[test]
fn inherited_component_count_conflicts_are_refused() {
    let dir = dictionary_fixture();
    std::fs::write(dir.path().join("base.toml"), SAMPLE).unwrap();
    let mut value: toml::Value =
        toml::from_str(&counted("vessel has part exactly_one pump")).unwrap();
    value["sentences"]
        .as_array_mut()
        .unwrap()
        .push("tank has part at_least_two pump".into());
    std::fs::write(
        dir.path().join("company.toml"),
        toml::to_string(&value).unwrap(),
    )
    .unwrap();
    let cause =
        Dictionary::load(dir.path(), &["ONT-001".into(), "company".into()], budget()).unwrap_err();
    assert!(
        cause.contains("vessel has part exactly_one pump"),
        "{cause}"
    );
    assert!(cause.contains("tank has part at_least_two pump"), "{cause}");
}

/// Sparkplug-style topics with no birth carry only their slash levels: the path gives the
/// levels and the leaf words give the property, unit and sort (EXAMPLE names), whether the
/// browse path is known or only the address.
#[test]
fn slash_levels_and_leaf_words_are_proposed_without_a_birth() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context");
    let dictionary = kyubi_context::dictionary_pack::Dictionary::load(
        &root.join("dictionary"),
        &["ONT-001".into()],
        budget(),
    )
    .unwrap();
    let engine = kyubi_context::schema_pack::Catalog::load(&root.join("schema"), budget())
        .unwrap()
        .select(&kyubi_context::schema_pack::Selection {
            packs: vec!["isa95".into()],
            ..Default::default()
        })
        .unwrap()
        .with_naming(
            kyubi_context::naming_pack::Naming::load(
                &root.join("naming"),
                &["industrial".into()],
                budget(),
            )
            .unwrap(),
        )
        .with_dictionary(dictionary.clone())
        .unwrap();
    let schema = engine.mapping_schema().unwrap();
    let known = kyubi_context::mapping_prefill::Known::default();
    let prefill =
        kyubi_context::mapping_prefill::Prefill::new(&dictionary.ontology, &[], &known, &schema);
    let cases = [
        ("EXAMPLE/Site/PLC1/AREA3/DEV1/PV", "DEV1", "", "", "reading"),
        (
            "EXAMPLE/Site/PLC1/AREA3/DEV1/busVoltage",
            "DEV1",
            "voltage",
            "", // Both V and kV are possible without source metadata.
            "",
        ),
        (
            "EXAMPLE/Site/PLC1/AREA3/DEV1/frequency",
            "DEV1",
            "frequency",
            "", // Both Hz and kHz are possible.
            "",
        ),
        (
            "EXAMPLE/Site/PLC1/AREA3/MAA2/actuDayRunTime",
            "MAA2",
            "duration",
            "",
            "",
        ),
        ("EXAMPLE/Site/PLC1/AREA3/pHValue", "", "ph", "pH", "reading"),
    ];
    for browsed in [true, false] {
        for (address, equipment, property, unit, sort) in cases {
            let variable = kyubi_adapter_contract::discovery::BrowseVariable {
                node: address.into(),
                name: String::new(),
                display_name: address.into(),
                path: if browsed {
                    address.split('/').map(str::to_owned).collect()
                } else {
                    vec![]
                },
                parent_type: None,
                suggested: kyubi_core::PayloadEncoding::Json,
                names: None,
            };
            let mut row = kyubi_context::RawMappingRow::default();
            prefill.fill_row(&mut row, &variable, None);
            let at = format!("{address} browsed={browsed}");
            assert_eq!(row.cell("area"), "AREA3", "{at}");
            assert_eq!(row.cell("equipment"), equipment, "{at}");
            assert_eq!(row.cell("signal_property"), property, "{at}");
            assert_eq!(row.cell("uom"), unit, "{at}");
            assert_eq!(row.cell("signal_sort"), sort, "{at}");
            assert!(row.guessed.contains("area=AREA3"), "{at}: {}", row.guessed);
            assert!(row.cell("instrument_tag").is_empty(), "{at}");
        }
    }
}

#[test]
fn a_generic_word_is_never_read_from_a_name_and_status_is_a_state() {
    let ontology = &sample().ontology;
    // Status is ONT-001's state, by synonym; no second word.
    assert_eq!(
        ontology.suggest_property(None, "BoilerStatus").as_deref(),
        Some("state")
    );
    assert!(!ontology.has_property("status"));
    // A generic word names the sort of signal, not what it measures: the real measure wins,
    // a letter code wins, and alone it reads as nothing.
    assert_eq!(
        ontology.suggest_property(None, "pHValue").as_deref(),
        Some("ph")
    );
    assert_eq!(
        ontology.suggest_property(None, "TT101.Value").as_deref(),
        Some("temperature")
    );
    assert_eq!(ontology.suggest_property(None, "Value"), None);
    assert!(
        ontology.has_property("value"),
        "it is still a word cards can name"
    );
}

/// Check 1 and 2 (docs/designs/thesaurus.md): one word, one meaning per group; a word in two
/// groups is listed, not refused.
#[test]
fn a_word_names_one_meaning_per_group_and_two_groups_are_listed_as_ambiguous() {
    let mut dictionary = sample();
    let class = |name: &str| {
        dictionary
            .concept_ids
            .id(ConceptGroup::EquipmentClass, name)
            .unwrap()
    };
    let (pump, tank) = (class("centrifugal-pump"), class("tank"));
    let unused = class("vessel");
    let level = dictionary
        .concept_ids
        .id(ConceptGroup::SignalProperty, "level")
        .unwrap();
    let refused = dictionary.set_accepted_words(
        "de",
        [
            (
                pump,
                "Kreiselpumpe".to_owned(),
                vec!["Pumpe".to_owned()],
                WordSource::Signed,
            ),
            (
                tank,
                "Behälter".to_owned(),
                vec!["PUMPE".to_owned()],
                WordSource::Shipped,
            ),
            (
                level,
                "Füllstand".to_owned(),
                vec!["Behälter".to_owned()],
                WordSource::Shipped,
            ),
        ],
    );
    // The tank may not take the pump's word; the level (another group) may share the tank's.
    assert_eq!(
        refused,
        [format!(
            "de: \"PUMPE\" already names #{pump}; not taken for #{tank}"
        )]
    );
    assert_eq!(
        dictionary
            .concepts_for_word("de", "pumpe")
            .map(|ids| ids.iter().copied().collect::<Vec<_>>()),
        Some(vec![pump])
    );
    let one = |id, word: &str| vec![(id, vec![word.to_owned()])];
    assert_eq!(
        dictionary.word_taken("de", &one(tank, "pumpe")),
        Some(("pumpe".to_owned(), pump))
    );
    assert_eq!(dictionary.word_taken("de", &one(level, "pumpe")), None);
    // Two meanings of one kind given one new word in the same decision: refused.
    let batch = [one(tank, "Speicher"), one(unused, "SPEICHER")].concat();
    assert_eq!(
        dictionary.word_taken("de", &batch),
        Some(("SPEICHER".to_owned(), tank))
    );
    assert_eq!(dictionary.word_taken("de", &batch[..1]), None);
    // One decision moves the pump's word to the tank: the pump is worded anew without it.
    let moved = [one(pump, "Kreiselpumpe"), one(tank, "Pumpe")].concat();
    assert_eq!(dictionary.word_taken("de", &moved), None);
    // Still refused when the pump keeps it in the same decision.
    let kept = [one(pump, "PUMPE"), one(tank, "Pumpe")].concat();
    assert_eq!(
        dictionary.word_taken("de", &kept),
        Some(("Pumpe".to_owned(), pump))
    );
    let mut pair = vec![tank, level];
    pair.sort();
    assert_eq!(dictionary.ambiguous_words("de"), [("behalter", pair)]);
    // A word that folds to nothing (U+3164 HANGUL FILLER, a zero-width space) names nothing:
    // refused before it is signed.
    assert_eq!(
        dictionary.word_names_nothing("de", &one(tank, "\u{3164}\u{200b}")),
        Some("\u{3164}\u{200b}".to_owned())
    );
    assert_eq!(
        dictionary.word_names_nothing("de", &one(tank, "Speicher")),
        None
    );
}

/// A word that names a kind and a measure in a pack's language is refused in a sentence as
/// ambiguous, never read as either.
#[test]
fn a_sentence_word_naming_a_kind_and_a_measure_is_refused_as_ambiguous() {
    let shipped = sample();
    let tank = shipped
        .concept_ids
        .id(ConceptGroup::EquipmentClass, "tank")
        .unwrap();
    let level = shipped
        .concept_ids
        .id(ConceptGroup::SignalProperty, "level")
        .unwrap();
    let dir = with_language(&format!(
        "language = \"ja\"\nname = \"日本語\"\ndictionary = \"ONT-001\"\n\n[fold]\ncase = false\nstrip_marks = []\nreplace = []\nseparators = [\" \"]\n\n\
         [[equipment_classes]]\nid = {tank}\nlabel = \"タンク\"\n\n\
         [[signal_properties]]\nid = {level}\nlabel = \"レベル\"\nsynonyms = [\"タンク\"]\n"
    ));
    std::fs::create_dir(dir.path().join("site-languages")).unwrap();
    std::fs::write(
        dir.path().join("site-languages/ja.toml"),
        "language = \"ja\"\nname = \"日本語\"\ndictionary = \"SITE-JA\"\n\n[fold]\ncase = false\nstrip_marks = []\nreplace = []\nseparators = [\" \"]\n",
    )
    .unwrap();
    let pack = |sentence: &str| {
        format!(
            "id = \"SITE-JA\"\nversion = \"1\"\nextends = [\"ONT-001\"]\nlanguage_folder = \"site-languages\"\nbase_language = \"ja\"\n\
             sentences = [\"{sentence}\"]\n\n\
             [grammar]\ncondition = \"if\"\none_of = \"one of\"\nseparator = \"or\"\nsort = \"as\"\n\
             verbs = [{{ \"text\" = \"can have\", \"action\" = \"allowed\" }}]\n"
        )
    };
    std::fs::write(
        dir.path().join("site-ja.toml"),
        pack("タンク can have レベル"),
    )
    .unwrap();
    let refused =
        Dictionary::load(dir.path(), &["ONT-001".into(), "SITE-JA".into()], budget()).unwrap_err();
    assert!(
        refused.contains("ambiguous")
            && refused.contains(&format!("#{tank}"))
            && refused.contains(&format!("#{level}")),
        "{refused}"
    );
    std::fs::write(
        dir.path().join("site-ja.toml"),
        pack("tank can have レベル"),
    )
    .unwrap();
    Dictionary::load(dir.path(), &["ONT-001".into(), "SITE-JA".into()], budget()).unwrap();
}

/// A language file without its spelling rule is refused at load, with the reason.
#[test]
fn a_language_file_without_its_fold_table_is_refused() {
    let dir = with_language("language = \"ja\"\nname = \"日本語\"\ndictionary = \"ONT-001\"\n");
    let refused = Dictionary::load(dir.path(), &["ONT-001".into()], budget()).unwrap_err();
    assert!(
        refused.contains("ja.toml") && refused.contains("[fold]"),
        "{refused}"
    );
}

/// A look-alike letter from another script in a language file's word is refused.
#[test]
fn a_language_file_word_mixing_scripts_is_refused() {
    let tank = sample()
        .concept_ids
        .id(ConceptGroup::EquipmentClass, "tank")
        .unwrap();
    let dir = with_language(&format!(
        "language = \"ja\"\nname = \"日本語\"\ndictionary = \"ONT-001\"\n\n[fold]\ncase = false\nstrip_marks = []\nreplace = []\nseparators = [\" \"]\n\n\
         [[equipment_classes]]\nid = {tank}\nlabel = \"Тank\"\n"
    ));
    let refused = Dictionary::load(dir.path(), &["ONT-001".into()], budget()).unwrap_err();
    assert!(refused.contains(&format!("{tank}")), "{refused}");
}

/// A copy of the shipped dictionary folder with one more language file: data only, no code.
fn with_language(file: &str) -> tempfile::TempDir {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/dictionary"),
        dir.path(),
    );
    std::fs::write(dir.path().join("languages/ja.toml"), file).unwrap();
    dir
}

/// A fourth language, in another script, works from its file alone; both checks hold in it.
#[test]
fn a_fourth_language_is_data_only_and_keeps_one_word_one_meaning() {
    let shipped = sample();
    let id = |group, name: &str| shipped.concept_ids.id(group, name).unwrap();
    let pump = id(ConceptGroup::EquipmentClass, "centrifugal-pump");
    let tank = id(ConceptGroup::EquipmentClass, "tank");
    let level = id(ConceptGroup::SignalProperty, "level");
    let file = |tank_words: &str| {
        format!(
            "language = \"ja\"\nname = \"日本語\"\ndictionary = \"ONT-001\"\n\n[fold]\ncase = false\nstrip_marks = []\nreplace = []\nseparators = [\"_\", \"-\", \".\", \" \", \"・\"]\n\n\
             [[equipment_classes]]\nid = {pump}\nlabel = \"遠心ポンプ\"\nsynonyms = [\"ポンプ\"]\n\n\
             [[equipment_classes]]\nid = {tank}\nlabel = \"タンク\"\nsynonyms = [{tank_words}]\n\n\
             [[signal_properties]]\nid = {level}\nlabel = \"レベル\"\nsynonyms = [\"タンク\"]\n"
        )
    };
    // A valid fourth language: loaded, its words name its meanings, and a word shared across
    // groups (the tank and the level) is listed as ambiguous, never refused.
    let ok = with_language(&file("\"槽\""));
    let mut dictionary = Dictionary::load(ok.path(), &["ONT-001".into()], budget()).unwrap();
    assert!(dictionary.language_coverage().contains_key("ja"));
    let accepted: Vec<_> = [pump, tank, level]
        .into_iter()
        .map(|id| {
            let w = dictionary.wording("ja", id).unwrap();
            (id, w.label.clone(), w.synonyms.clone(), WordSource::Shipped)
        })
        .collect();
    assert!(dictionary.set_accepted_words("ja", accepted).is_empty());
    assert_eq!(
        dictionary
            .concepts_for_word("ja", "ポンプ")
            .map(|ids| ids.iter().copied().collect::<Vec<_>>()),
        Some(vec![pump])
    );
    assert!(
        dictionary
            .ambiguous_words("ja")
            .iter()
            .any(|(_, ids)| ids.contains(&tank) && ids.contains(&level))
    );
    // The same file with the tank taking the pump's word: refused, naming both numbers.
    let clash = with_language(&file("\"ポンプ\""));
    let refused = Dictionary::load(clash.path(), &["ONT-001".into()], budget()).unwrap_err();
    assert!(
        refused.contains("one word, one meaning per group")
            && refused.contains(&format!("#{pump}"))
            && refused.contains(&format!("#{tank}")),
        "{refused}"
    );
}

/// A company pack in German: its own grammar and the dictionary's German words, no English.
/// Its sentences compile to the same meanings as the English names would.
#[test]
fn a_company_pack_writes_its_rules_in_its_own_language() {
    let dir = with_language(
        "language = \"ja\"\nname = \"日本語\"\ndictionary = \"ONT-001\"\n\n[fold]\ncase = false\nstrip_marks = []\nreplace = []\nseparators = [\" \"]\n",
    );
    std::fs::create_dir(dir.path().join("site-languages")).unwrap();
    std::fs::write(
        dir.path().join("site-languages/de.toml"),
        "language = \"de\"\nname = \"Deutsch\"\ndictionary = \"SITE-DE\"\n\n[fold]\ncase = true\nstrip_marks = [\"Latin\"]\nreplace = []\nseparators = [\"_\", \"-\", \".\", \" \"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("site-de.toml"),
        "id = \"SITE-DE\"\nversion = \"1\"\nextends = [\"ONT-001\"]\nlanguage_folder = \"site-languages\"\nbase_language = \"de\"\n\
         sentences = [\"Pumpe kann haben Beschleunigung\", \"Zentrifuge muss haben Zeit\"]\n\n\
         [grammar]\ncondition = \"wenn es hat\"\none_of = \"eines von\"\nseparator = \"oder\"\nsort = \"als\"\n\
         verbs = [{ \"text\" = \"muss haben\", \"action\" = \"required\" }, { \"text\" = \"kann haben\", \"action\" = \"allowed\" }, { \"text\" = \"ist ein\", \"action\" = \"parent\" }]\n",
    )
    .unwrap();
    let dictionary =
        Dictionary::load(dir.path(), &["ONT-001".into(), "SITE-DE".into()], budget()).unwrap();
    let port: &dyn ContextResolver = &dictionary.ontology;
    let rule = |kind: &str| {
        port.expected(kind)
            .into_iter()
            .map(|e| (e.effect, e.alternatives[0].measure.clone()))
            .collect::<Vec<_>>()
    };
    assert!(rule("pump").contains(&(ExpectationEffect::Allowed, "acceleration".into())));
    assert!(rule("centrifuge").contains(&(ExpectationEffect::Required, "duration".into())));
}

/// Frozen keys (docs/designs/thesaurus.md): every key in the shipped dictionary is the one the
/// permanent registry gave its number, and every registered number is still in the dictionary.
/// Renaming a key, or giving it another number, fails here; only labels change.
#[test]
fn every_key_is_frozen_to_its_registered_number() {
    let registry: toml::Value =
        toml::from_str(include_str!("../../../../ontology/id-ranges.toml")).unwrap();
    let pack = registry["packs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["dictionary"].as_str() == Some("ONT-001"))
        .unwrap();
    let dictionary = sample();
    for (table, group) in [
        ("equipment_classes", ConceptGroup::EquipmentClass),
        ("signal_properties", ConceptGroup::SignalProperty),
        ("units", ConceptGroup::Unit),
        ("link_kinds", ConceptGroup::LinkKind),
    ] {
        let registered = pack["entries"][table].as_table().unwrap();
        for (key, number) in registered {
            let number = u32::try_from(number.as_integer().unwrap()).unwrap();
            assert_eq!(
                dictionary
                    .concept_ids
                    .id(group, key)
                    .map(std::num::NonZeroU32::get),
                Some(number),
                "{table}: the registry gives {key} #{number}; the dictionary must keep that key and number"
            );
        }
        let shipped = dictionary
            .concept_ids
            .after(None)
            .filter(|(_, g, _)| *g == group)
            .count();
        assert_eq!(
            shipped,
            registered.len(),
            "{table}: a key the registry does not hold"
        );
    }
}

/// Thesaurus 1c: a meaning typed in any installed language, as a key or as `#number`, imports as
/// its frozen key; a word naming two meanings of the kind is said, not guessed.
#[test]
fn imported_words_in_any_language_become_frozen_keys() {
    use kyubi_context::mapping_rules::RawMappingRow;
    let mut dictionary = sample();
    let pump = dictionary
        .concept_ids
        .id(ConceptGroup::EquipmentClass, "centrifugal-pump")
        .unwrap();
    let candidate = dictionary.wording("de", pump).unwrap();
    assert!(
        dictionary
            .set_accepted_words(
                "de",
                [(
                    pump,
                    candidate.label.clone(),
                    candidate.synonyms.clone(),
                    WordSource::Signed,
                )]
            )
            .is_empty()
    );
    let row = |n: usize, kind: &str, measure: &str| RawMappingRow {
        row: n,
        equipment_class: kind.into(),
        signal_property: measure.into(),
        ..RawMappingRow::default()
    };
    let mut rows = vec![
        row(2, "Kreiselpumpe", "level"),
        row(3, &format!("#{pump}"), ""),
        row(4, "centrifugal-pump", ""),
        row(5, "no-such-kind", ""),
        row(6, "#182", ""),
    ];
    let said = dictionary.word_keys(&mut rows);
    let kinds: Vec<&str> = rows.iter().map(|r| r.equipment_class.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "centrifugal-pump",
            "centrifugal-pump",
            "centrifugal-pump",
            "no-such-kind",
            "#182"
        ]
    );
    assert_eq!(rows[0].signal_property, "level");
    // #182 is a measure, not a kind: said, left as typed.
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("row 6"));
}
