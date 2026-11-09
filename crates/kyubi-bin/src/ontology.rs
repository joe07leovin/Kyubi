//! Loading the ONT-001 file (`ontology/ont-001.json`) into core's [`Ontology`].
//!
//! The file lists equipment classes and signal properties, each with a description, synonyms and,
//! where relevant, a parent and an ISA-5.1 letter, and the units table. Core reads the names, the
//! synonyms, the letters and the units; the file is checked here so a typo in a parent or a
//! duplicate word is found at startup. The file is first checked against
//! `ontology/ont-001.schema.json` (built in, so the check does not depend on where the program
//! runs), so a wrong shape is reported with its place in the file. If the file cannot be used the
//! shipped file (built into the binary) is used, with a warning.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context as _, anyhow};
use kyubi_core::mapping_ontology::{Ontology, Term as CoreTerm, Unit};
use kyubi_mapping_xlsx::{AllowedTerm, AllowedValues};
use serde::Deserialize;

/// The JSON Schema of the file, `ontology/ont-001.schema.json`.
const SCHEMA: &str = include_str!("../../../ontology/ont-001.schema.json");

/// The ontology file shipped with the program: the lists used when none is configured or the
/// configured file cannot be used, and the source of descriptions then.
const SHIPPED: &str = include_str!("../../../ontology/ont-001.json");

/// The file as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OntologyFile {
    #[serde(default)]
    #[allow(dead_code)]
    comment: Option<String>,
    id: String,
    version: String,
    equipment_classes: Vec<Term>,
    signal_properties: Vec<Term>,
    #[serde(default)]
    units: Vec<UnitRow>,
}

/// One class or property.
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Term {
    name: String,
    description: String,
    parent: Option<String>,
    #[serde(default)]
    synonyms: Vec<String>,
    isa_letter: Option<String>,
    #[serde(default)]
    must_have: Vec<String>,
    #[serde(default)]
    can_have: Vec<String>,
    #[serde(default)]
    cannot_have: Vec<String>,
    #[serde(default)]
    parts: Vec<String>,
}

/// One line of the units table.
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct UnitRow {
    code: String,
    display: String,
    measures: Option<String>,
}

/// The ontology from `path` if one is configured and valid; otherwise the shipped lists, with a
/// warning when a file was configured.
pub fn load_or_shipped(path: Option<&Path>) -> Ontology {
    let Some(path) = path else {
        return shipped();
    };
    match load(path) {
        Ok(ontology) => ontology,
        Err(error) => {
            tracing::warn!("{error:#}; using the shipped ONT-001 lists");
            shipped()
        }
    }
}

/// The ontology of the shipped file.
pub fn shipped() -> Ontology {
    // The shipped file is checked by a test; an unusable one would only leave the lists empty.
    parse(SHIPPED).unwrap_or_else(|_| Ontology::new(Vec::new(), Vec::new(), Vec::new()))
}

/// The ontology file in use: the configured one if it is valid, else the shipped one (the warning
/// is given by [`load_or_shipped`]).
fn file_in_use(path: Option<&Path>) -> Option<OntologyFile> {
    path.and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| checked(&text).ok())
        .or_else(|| checked(SHIPPED).ok())
}

/// The terms of the configured ontology with their descriptions, and its units table, for the
/// workbook's Allowed-words sheet; the shipped file's if none is configured or it cannot be used.
pub fn allowed_values(path: Option<&Path>) -> AllowedValues {
    let terms = |terms: Vec<Term>| -> Vec<AllowedTerm> {
        terms
            .into_iter()
            .map(|t| AllowedTerm {
                name: t.name,
                description: t.description,
                parent: t.parent.unwrap_or_default(),
            })
            .collect()
    };
    file_in_use(path).map_or_else(AllowedValues::default, |f| AllowedValues {
        equipment_classes: terms(f.equipment_classes),
        signal_properties: terms(f.signal_properties),
        units: f.units.into_iter().map(unit).collect(),
    })
}

fn unit(row: UnitRow) -> Unit {
    Unit {
        code: row.code,
        display: row.display,
        measures: row.measures,
    }
}

/// Reads and checks one ontology file.
fn load(path: &Path) -> anyhow::Result<Ontology> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read the ontology {}", path.display()))?;
    parse(&text).with_context(|| format!("the ontology {} is not valid", path.display()))
}

fn parse(text: &str) -> anyhow::Result<Ontology> {
    let file = checked(text)?;
    let classes = core_terms(&file.equipment_classes);
    let properties = core_terms(&file.signal_properties);
    Ok(Ontology::new(
        classes,
        properties,
        file.units.into_iter().map(unit).collect(),
    ))
}

fn core_terms(terms: &[Term]) -> Vec<CoreTerm> {
    terms
        .iter()
        .map(|t| {
            let mut term = CoreTerm::new(t.name.as_str()).with_synonyms(t.synonyms.iter().cloned());
            if let Some(parent) = &t.parent {
                term = term.with_parent(parent.as_str());
            }
            if let Some(letter) = t.isa_letter.as_deref().and_then(|l| l.chars().next()) {
                term = term.with_isa_letter(letter);
            }
            term.must_have = t.must_have.clone();
            term.can_have = t.can_have.clone();
            term.cannot_have = t.cannot_have.clone();
            term.parts = t.parts.clone();
            term
        })
        .collect()
}

/// Walks parent links from `term`, returning ancestors in order (parent first).
fn ancestor_chain<'a>(terms: &'a [Term], term: &'a Term) -> Vec<&'a Term> {
    let mut result = Vec::new();
    let mut current = term;
    for _ in 0..=terms.len() {
        let Some(parent) = current.parent.as_deref() else {
            break;
        };
        let Some(parent_term) = terms.iter().find(|t| t.name == parent) else {
            break;
        };
        result.push(parent_term);
        current = parent_term;
    }
    result
}

/// Checks that no child contradicts an ancestor's rule fields (ADR 0017): a child may not put a
/// measure in `cannot_have` that an ancestor has in `must_have` or `can_have`, nor the reverse.
fn check_rule_contradictions(terms: &[Term], list: &str) -> anyhow::Result<()> {
    for term in terms {
        for ancestor in ancestor_chain(terms, term) {
            for m in &term.cannot_have {
                if ancestor.must_have.contains(m) || ancestor.can_have.contains(m) {
                    return Err(anyhow!(
                        "{list}: \"{}\" has \"{m}\" in cannot_have but ancestor \"{}\" has it in must_have or can_have",
                        term.name,
                        ancestor.name
                    ));
                }
            }
            for m in term.must_have.iter().chain(term.can_have.iter()) {
                if ancestor.cannot_have.contains(m) {
                    return Err(anyhow!(
                        "{list}: \"{}\" has \"{m}\" in must_have or can_have but ancestor \"{}\" has it in cannot_have",
                        term.name,
                        ancestor.name
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The text checked against the schema, read, and checked for sense (names, parents, synonyms,
/// units).
fn checked(text: &str) -> anyhow::Result<OntologyFile> {
    let value: serde_json::Value = serde_json::from_str(text)?;
    check_schema(&value)?;
    let file: OntologyFile = serde_json::from_value(value)?;
    if file.id.trim().is_empty() || file.version.trim().is_empty() {
        return Err(anyhow!("`id` and `version` must be set"));
    }
    names(&file.equipment_classes, "equipment_classes")?;
    names(&file.signal_properties, "signal_properties")?;
    check_rule_contradictions(&file.equipment_classes, "equipment_classes")?;
    let letters: Vec<&str> = file
        .signal_properties
        .iter()
        .filter_map(|t| t.isa_letter.as_deref())
        .collect();
    let distinct: HashSet<&str> = letters.iter().copied().collect();
    if distinct.len() != letters.len() {
        return Err(anyhow!(
            "signal_properties: an isa_letter is used by two properties"
        ));
    }
    check_units(&file.units, &file.signal_properties)?;
    Ok(file)
}

/// Checks the document against the built-in JSON Schema; every problem is reported, with its place.
fn check_schema(value: &serde_json::Value) -> anyhow::Result<()> {
    let schema: serde_json::Value =
        serde_json::from_str(SCHEMA).context("the built-in schema is broken")?;
    let validator = jsonschema::validator_for(&schema).context("the built-in schema is broken")?;
    let problems: Vec<String> = validator
        .iter_errors(value)
        .map(|e| format!("{} (at {})", e, e.instance_path()))
        .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(anyhow!(
            "does not match ont-001.schema.json: {}",
            problems.join("; ")
        ))
    }
}

/// The names of a list, checked: each a segment (`[a-z0-9-]`), unique, described, any parent in
/// the same list, and every synonym used once in the list (not as another term's name or synonym).
fn names(terms: &[Term], list: &str) -> anyhow::Result<()> {
    let mut seen = HashSet::new();
    for term in terms {
        let valid = !term.name.is_empty()
            && term
                .name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !valid {
            return Err(anyhow!("{list}: \"{}\" is not a valid name", term.name));
        }
        if !seen.insert(term.name.as_str()) {
            return Err(anyhow!("{list}: \"{}\" appears twice", term.name));
        }
        if term.description.trim().is_empty() {
            return Err(anyhow!("{list}: \"{}\" has no description", term.name));
        }
    }
    for term in terms {
        if let Some(parent) = &term.parent
            && !seen.contains(parent.as_str())
        {
            return Err(anyhow!(
                "{list}: the parent \"{parent}\" of \"{}\" is not in the list",
                term.name
            ));
        }
    }
    inheritance(terms, list)?;
    let mut words: HashSet<String> = terms.iter().map(|t| t.name.clone()).collect();
    for term in terms {
        for synonym in &term.synonyms {
            if !words.insert(synonym.to_ascii_lowercase()) {
                return Err(anyhow!(
                    "{list}: the synonym \"{synonym}\" of \"{}\" is already a name or a synonym",
                    term.name
                ));
            }
        }
    }
    Ok(())
}

/// The parent links checked as an inheritance tree (ADR 0017): no term is its own ancestor. A
/// child may add to what its ancestors say but never contradict it; the fields a child could
/// contradict (expected measures, rules, default units) arrive with the Ontology evidence
/// milestone and are checked here, once they exist. Synonyms and meaning do not inherit.
fn inheritance(terms: &[Term], list: &str) -> anyhow::Result<()> {
    for term in terms {
        let mut current = term;
        for _ in 0..=terms.len() {
            let Some(parent) = current.parent.as_deref() else {
                break;
            };
            if parent == term.name {
                return Err(anyhow!(
                    "{list}: \"{}\" is its own ancestor (parent cycle)",
                    term.name
                ));
            }
            match terms.iter().find(|t| t.name == parent) {
                Some(next) => current = next,
                None => break,
            }
        }
    }
    Ok(())
}

/// The units table, checked: codes and written forms unique (ignoring case), and a property a unit
/// measures is in the list.
fn check_units(units: &[UnitRow], properties: &[Term]) -> anyhow::Result<()> {
    let mut written = HashSet::new();
    for row in units {
        let mut forms = vec![row.code.to_lowercase()];
        if row.display.to_lowercase() != forms[0] {
            forms.push(row.display.to_lowercase());
        }
        for form in forms {
            if !written.insert(form) {
                return Err(anyhow!(
                    "units: \"{}\" is written the same as another unit",
                    row.code
                ));
            }
        }
        if let Some(measures) = &row.measures
            && !properties.iter().any(|t| &t.name == measures)
        {
            return Err(anyhow!(
                "units: \"{}\" measures \"{measures}\", which is not a signal property",
                row.code
            ));
        }
    }
    Ok(())
}

/// One machine type or measure as `ontology show` lists it.
pub struct TermInfo {
    /// The stored word.
    pub name: String,
    /// What it means.
    pub description: String,
    /// The broader word it is a kind of, if any.
    pub parent: Option<String>,
    /// Other ways a plant writes it.
    pub synonyms: Vec<String>,
}

/// The ontology in use, for display.
pub struct OntologyInfo {
    /// The ontology's id (`ONT-001`).
    pub id: String,
    /// Its version.
    pub version: String,
    /// The machine types (`equipment_class`).
    pub machine_types: Vec<TermInfo>,
    /// The measures (`signal_property`).
    pub measures: Vec<TermInfo>,
}

/// The configured ontology if it is valid, else the shipped one (the warning is given by
/// [`load_or_shipped`]).
pub fn info(path: Option<&Path>) -> Option<OntologyInfo> {
    let info = |terms: Vec<Term>| {
        terms
            .into_iter()
            .map(|t| TermInfo {
                name: t.name,
                description: t.description,
                parent: t.parent,
                synonyms: t.synonyms,
            })
            .collect()
    };
    file_in_use(path).map(|f| OntologyInfo {
        id: f.id,
        version: f.version,
        machine_types: info(f.equipment_classes),
        measures: info(f.signal_properties),
    })
}

#[cfg(test)]
mod tests {
    use kyubi_core::mapping_ontology::unit_code;

    use super::*;

    fn file_path() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ontology/ont-001.json")
    }

    #[test]
    fn the_shipped_file_loads_and_is_the_file_on_disk() {
        let loaded = load(&file_path()).unwrap();
        assert_eq!(loaded, shipped());
        assert!(loaded.has_class("tank") && loaded.has_property("state"));
        assert!(loaded.units().len() > 30);
    }

    #[test]
    fn the_shipped_words_suggest_what_the_plant_writes() {
        let ontology = shipped();
        let class = |text: &str| ontology.suggest_class(None, text);
        let property = |text: &str| ontology.suggest_property(None, text);
        assert_eq!(class("TK-201").as_deref(), Some("tank"));
        assert_eq!(class("P205").as_deref(), Some("pump"));
        assert_eq!(property("Temp").as_deref(), Some("temperature"));
        assert_eq!(property("Running").as_deref(), Some("state"));
        assert_eq!(property("ValveOpen").as_deref(), Some("state"));
        assert_eq!(property("LT-101").as_deref(), Some("level"));
        assert_eq!(
            ontology.suggest_property(Some("°C"), "X").as_deref(),
            Some("temperature")
        );
        assert_eq!(unit_code(ontology.units(), "°C"), "degC");
    }

    #[test]
    fn the_allowed_values_carry_the_descriptions_and_follow_the_files_lists() {
        let shipped = allowed_values(Some(&file_path()));
        let names: Vec<&str> = shipped
            .equipment_classes
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(names.len(), 12);
        assert!(
            shipped
                .equipment_classes
                .iter()
                .all(|t| !t.description.is_empty())
        );
        assert_eq!(
            shipped
                .signal_properties
                .iter()
                .find(|t| t.name == "ph")
                .map(|t| t.parent.as_str()),
            Some("analysis")
        );
        assert!(shipped.units.iter().any(|u| u.display == "°C"));
        // Nothing configured, or a broken file: the shipped lists.
        assert_eq!(allowed_values(None), shipped);
        let dir = tempfile::tempdir().unwrap();
        let broken = dir.path().join("broken.json");
        std::fs::write(&broken, "{}").unwrap();
        assert_eq!(allowed_values(Some(&broken)), shipped);
    }

    #[test]
    fn a_parent_cycle_is_refused() {
        let text = r#"{"id":"X","version":"1","equipment_classes":[{"name":"a","description":"d","parent":"b"},{"name":"b","description":"d","parent":"a"}],"signal_properties":[]}"#;
        let error = format!("{:#}", parse(text).err().unwrap());
        assert!(error.contains("its own ancestor"), "{error}");
    }

    #[test]
    fn the_shipped_tree_has_reactors_below_vessel() {
        let o = shipped();
        assert!(o.is_a("reactor", "vessel") && !o.is_a("pump", "vessel"));
    }

    #[test]
    fn the_shipped_parents_are_the_vessel_like_classes_and_nothing_else() {
        let o = shipped();
        let mut below = o.descendants("vessel");
        below.sort_unstable();
        assert_eq!(below, ["boiler", "crystallizer", "reactor", "tank"]);
        for machine in [
            "centrifuge",
            "pump",
            "agitator",
            "valve",
            "heat-exchanger",
            "compressor",
            "scrubber",
        ] {
            assert!(!o.is_a(machine, "vessel"), "{machine} is not a vessel");
        }
    }

    #[test]
    fn a_parent_must_be_in_the_list() {
        let text = r#"{"id":"X","version":"1","equipment_classes":[{"name":"a","description":"d","parent":"b"}],"signal_properties":[]}"#;
        let error = format!("{:#}", parse(text).err().unwrap());
        assert!(error.contains("parent \"b\""), "{error}");
    }

    #[test]
    fn bad_names_and_duplicates_are_refused() {
        let with = |name: &str, again: &str| {
            format!(
                r#"{{"id":"X","version":"1","equipment_classes":[{{"name":"{name}","description":"d"}},{{"name":"{again}","description":"d"}}],"signal_properties":[]}}"#
            )
        };
        assert!(parse(&with("a", "a")).is_err());
        assert!(parse(&with("Tank", "b")).is_err());
        assert!(parse(&with("a", "b")).is_ok());
    }

    #[test]
    fn a_synonym_may_be_used_once_in_a_list() {
        let with = |first: &str, second: &str| {
            format!(
                r#"{{"id":"X","version":"1","equipment_classes":[{{"name":"a","description":"d","synonyms":[{first}]}},{{"name":"b","description":"d","synonyms":[{second}]}}],"signal_properties":[]}}"#
            )
        };
        assert!(parse(&with(r#""x""#, r#""y""#)).is_ok());
        let twice = format!("{:#}", parse(&with(r#""x""#, r#""X""#)).err().unwrap());
        assert!(twice.contains("synonym \"X\""), "{twice}");
        assert!(parse(&with(r#""b""#, r#""y""#)).is_err(), "another's name");
    }

    #[test]
    fn units_must_be_unique_and_measure_a_known_property() {
        let with = |units: &str| {
            format!(
                r#"{{"id":"X","version":"1","equipment_classes":[],"signal_properties":[{{"name":"flow","description":"d"}}],"units":[{units}]}}"#
            )
        };
        let unit = |code: &str, display: &str, measures: &str| {
            format!(r#"{{"code":"{code}","display":"{display}","measures":"{measures}"}}"#)
        };
        assert!(parse(&with(&unit("m3/h", "m³/h", "flow"))).is_ok());
        let twice = [unit("a", "x", "flow"), unit("A", "y", "flow")].join(",");
        assert!(parse(&with(&twice)).is_err());
        let same_display = [unit("a", "x", "flow"), unit("b", "X", "flow")].join(",");
        assert!(parse(&with(&same_display)).is_err());
        let error = format!("{:#}", parse(&with(&unit("a", "x", "mood"))).err().unwrap());
        assert!(error.contains("not a signal property"), "{error}");
    }

    #[test]
    fn the_schema_reports_every_wrong_shape_with_its_place() {
        let text = r#"{"id":"X","version":"1","equipment_classes":[{"name":"a"}],"signal_properties":[{"name":"B","description":"d"}],"extra":1}"#;
        let error = format!("{:#}", parse(text).err().unwrap());
        assert!(error.contains("ont-001.schema.json"), "{error}");
        assert!(error.contains("/equipment_classes/0"), "{error}");
        assert!(error.contains("/signal_properties/0/name"), "{error}");
        assert!(error.contains("extra"), "{error}");
    }

    #[test]
    fn rule_fields_default_empty_on_old_files_without_them() {
        // A file that has no must_have/can_have/cannot_have/parts fields must still load.
        let text = r#"{"id":"X","version":"1","equipment_classes":[{"name":"tank","description":"d"}],"signal_properties":[]}"#;
        let ont = parse(text).expect("old file without rule fields must load");
        assert!(ont.has_class("tank"));
        let rules = ont.effective_rules("tank");
        assert!(rules.must_have.is_empty());
        assert!(rules.can_have.is_empty());
    }

    #[test]
    fn cannot_have_contradicting_ancestor_must_have_is_refused() {
        let text = r#"{
          "id":"X","version":"1",
          "equipment_classes":[
            {"name":"vessel","description":"d","must_have":["level"]},
            {"name":"tank","description":"d","parent":"vessel","cannot_have":["level"]}
          ],
          "signal_properties":[]
        }"#;
        let error = format!("{:#}", parse(text).err().unwrap());
        assert!(
            error.contains("cannot_have") && error.contains("level"),
            "{error}"
        );
    }

    #[test]
    fn must_have_contradicting_ancestor_cannot_have_is_refused() {
        let text = r#"{
          "id":"X","version":"1",
          "equipment_classes":[
            {"name":"vessel","description":"d","cannot_have":["speed"]},
            {"name":"tank","description":"d","parent":"vessel","must_have":["speed"]}
          ],
          "signal_properties":[]
        }"#;
        let error = format!("{:#}", parse(text).err().unwrap());
        assert!(
            error.contains("must_have") && error.contains("speed"),
            "{error}"
        );
    }

    #[test]
    fn cycles_are_still_refused_after_rule_field_addition() {
        let text = r#"{"id":"X","version":"1","equipment_classes":[{"name":"a","description":"d","parent":"b"},{"name":"b","description":"d","parent":"a"}],"signal_properties":[]}"#;
        let error = format!("{:#}", parse(text).err().unwrap());
        assert!(error.contains("its own ancestor"), "{error}");
    }

    #[test]
    fn the_shipped_effective_rules_for_tank_inherit_from_vessel() {
        let ont = shipped();
        let rules = ont.effective_rules("tank");
        let must: Vec<&str> = rules.must_have.iter().map(|e| e.measure.as_str()).collect();
        let can: Vec<&str> = rules.can_have.iter().map(|e| e.measure.as_str()).collect();
        // tank must have level (seed rule)
        assert!(must.contains(&"level"), "must_have={must:?}");
        // vessel can_have entries appear in tank's effective rules (inherited)
        assert!(
            can.contains(&"pressure") || can.contains(&"temperature"),
            "can_have={can:?}"
        );
    }

    #[test]
    fn a_missing_or_broken_file_falls_back_to_the_shipped_lists() {
        let dir = tempfile::tempdir().unwrap();
        let broken = dir.path().join("broken.json");
        std::fs::write(&broken, "{not json").unwrap();
        assert_eq!(load_or_shipped(Some(&broken)), shipped());
        assert_eq!(
            load_or_shipped(Some(&dir.path().join("none.json"))),
            shipped()
        );
        assert_eq!(load_or_shipped(None), shipped());
    }
}

/// Strict typed web read projection: configured invalid data never silently falls back.
pub(crate) fn graph(
    path: Option<&Path>,
    limit: std::num::NonZeroUsize,
) -> anyhow::Result<kyubi_web::graph::Graph> {
    use kyubi_web::graph::{Edge, Graph, Node};
    let bytes = path
        .map(|path| kyubi_fs::read_bounded(path, limit))
        .transpose()?;
    let text = bytes
        .as_deref()
        .map(std::str::from_utf8)
        .transpose()?
        .unwrap_or(SHIPPED);
    let file = checked(text)?;
    let ontology = parse(text)?;
    let provenance = format!(
        "{} v{} / {}",
        file.id,
        file.version,
        if path.is_some() {
            "configured definition"
        } else {
            "bundled definition"
        }
    );
    let id = |kind: &str, name: &str| format!("{}/{}/{kind}/{name}", file.id, file.version);
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for (kind, terms) in [
        ("class", &file.equipment_classes),
        ("measure", &file.signal_properties),
    ] {
        for term in terms {
            nodes.push(Node {
                id: id(kind, &term.name),
                label: term.name.clone(),
                kind: kind.into(),
                description: term.description.clone(),
            });
            if let Some(parent) = &term.parent {
                edges.push(Edge {
                    source: id(kind, &term.name),
                    target: id(kind, parent),
                    relation: "is a".into(),
                    origin: term.name.clone(),
                });
            }
            if kind == "class" {
                let rules = ontology.effective_rules(&term.name);
                for (relation, rules) in [
                    ("requires", rules.must_have),
                    ("allows", rules.can_have),
                    ("prohibits", rules.cannot_have),
                    ("has part", rules.parts),
                ] {
                    for rule in rules {
                        let target_kind = if relation == "has part" {
                            "class"
                        } else {
                            "measure"
                        };
                        edges.push(Edge {
                            source: id(kind, &term.name),
                            target: id(target_kind, &rule.measure),
                            relation: relation.into(),
                            origin: rule.origin,
                        });
                    }
                }
            }
        }
    }
    anyhow::ensure!(
        edges
            .iter()
            .all(|e| nodes.iter().any(|n| n.id == e.source)
                && nodes.iter().any(|n| n.id == e.target)),
        "Ontology relation references an undefined term"
    );
    Ok(Graph {
        provenance,
        nodes,
        edges,
    })
}

#[cfg(test)]
mod graph_tests {
    #[test]
    fn graph_is_typed_and_configured_corruption_does_not_fall_back() {
        let limit = crate::settings::bootstrap().runtime.runtime_input_max_bytes;
        let result = super::graph(None, limit);
        assert!(
            result
                .as_ref()
                .is_ok_and(|g| !g.nodes.is_empty() && !g.edges.is_empty())
        );
        let temp = tempfile::tempdir();
        assert!(temp.is_ok());
        if let Ok(temp) = temp {
            let path = temp.path().join("ontology.json");
            assert!(std::fs::write(&path, "invalid").is_ok());
            assert!(super::graph(Some(&path), limit).is_err());
        }
    }
}
