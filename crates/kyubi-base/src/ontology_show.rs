//! `kyubi ontology show`: ONT-001's machine types and measures with their meaning, the broader
//! word each is a kind of and its synonyms, and which the current mapping uses and how often.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use anyhow::anyhow;
use kyubi_context::mapping_evidence::{
    EvidencePolicy, EvidenceWeights, SiteEvidenceInput, check_equipment_rules,
};
use kyubi_context::mapping_ontology::RuleEntry;
use kyubi_core::{WorkspaceReference, WorkspaceReferenceEntry};
use serde_json::json;
use termtree::Tree;

use crate::cli::OntologyShowArgs;
use crate::mapping_view::Stored;
use crate::style::{self, Stream, Tone};
use kyubi_collector::channels::Channels;
use kyubi_collector::ontology::{OntologyInfo, TermInfo};

fn compute_weights(
    info: &OntologyInfo,
    stored: &Stored,
    policy: &EvidencePolicy,
) -> EvidenceWeights {
    let exceptions = check_equipment_rules(&info.ontology, &stored.rows);
    EvidenceWeights::recompute(
        &info.ontology,
        &[SiteEvidenceInput {
            site: "",
            rows: &stored.rows,
            exceptions: &exceptions,
        }],
        policy.site_cap,
        policy.shrinkage_gamma,
    )
}

fn format_inherited_rules(class: &str, rules: &[RuleEntry]) -> String {
    if rules.is_empty() {
        return "-".to_owned();
    }
    rules
        .iter()
        .map(|rule| {
            if rule.origin == class {
                rule.measure.clone()
            } else {
                format!("{} (from {})", rule.measure, rule.origin)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_top_weights(weights: &EvidenceWeights, class: &str) -> String {
    let mut pairs: Vec<(&str, f64)> = weights
        .edges()
        .filter_map(|(c, m, w)| (c == class && w.mean() >= 0.30).then_some((m, w.mean())))
        .collect();
    pairs.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    if pairs.is_empty() {
        return "-".to_owned();
    }
    pairs
        .into_iter()
        .take(5)
        .map(|(m, theta)| format!("{m} ({theta:.2})"))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn reference(config: &Path) -> anyhow::Result<WorkspaceReference> {
    let channels = if config.try_exists()? {
        Some(Channels::load(config)?)
    } else {
        None
    };
    let path = channels.as_ref().and_then(|c| c.ontology.as_ref());
    let info =
        kyubi_collector::ontology::info(path).ok_or_else(|| anyhow!("no ontology can be read"))?;
    let ontology = &info.ontology;
    let stored = crate::mapping_view::load(config)?;
    let schema = kyubi_collector::workspace::load_for_edit(config)?
        .context
        .mapping_schema()?;
    let weights = compute_weights(&info, &stored, schema.evidence());
    let usage = counts(&stored, |row| row.equipment_class.as_str());
    let mut entries: Vec<_> =
        info.machine_types
            .iter()
            .map(|term| {
                let rules = ontology.effective_rules(&term.name);
                let mut details = vec![
                    term.description.clone(),
                    format!(
                        "Parent: {} | Mapped signals: {}",
                        term.parent.as_deref().unwrap_or("None"),
                        usage.get(term.name.as_str()).copied().unwrap_or(0),
                    ),
                ];
                for (label, rules) in [
                    ("Required", rules.must_have),
                    ("Allowed", rules.can_have),
                    ("Prohibited", rules.cannot_have),
                    ("Parts", rules.parts),
                ] {
                    details.extend(rules.into_iter().map(|rule| {
                        format!("{label}: {} (defined by {})", rule.measure, rule.origin)
                    }));
                }
                let top_weights = format_top_weights(&weights, &term.name);
                if top_weights != "-" {
                    details.push(format!("Evidence weights: {top_weights}"));
                }
                WorkspaceReferenceEntry {
                    label: term.name.clone(),
                    class: None,
                    details,
                }
            })
            .collect();
    let measure_usage = counts(&stored, |row| row.signal_property.as_str());
    entries.extend(info.measures.iter().map(|term| WorkspaceReferenceEntry {
        label: format!("Measure / {}", term.name),
        class: None,
        details: vec![
            term.description.clone(),
            format!("Parent: {}", term.parent.as_deref().unwrap_or("None")),
            format!(
                "Mapped signals: {}",
                measure_usage.get(term.name.as_str()).copied().unwrap_or(0)
            ),
            format!("Synonyms: {}", term.synonyms.join(", ")),
        ],
    }));
    Ok(WorkspaceReference {
        summary: format!("{} v{} | Classes and measures", info.id, info.version),
        entries,
    })
}

/// Runs the command on the terminal.
pub fn run(config: &Path, args: &OntologyShowArgs) -> anyhow::Result<()> {
    let channels = if config.try_exists()? {
        Some(Channels::load(config)?)
    } else {
        None
    };
    let path = channels.as_ref().and_then(|c| c.ontology.as_ref());
    let info =
        kyubi_collector::ontology::info(path).ok_or_else(|| anyhow!("no ontology can be read"))?;
    let stored = crate::mapping_view::load(config)?;
    let schema = kyubi_collector::workspace::load_for_edit(config)?
        .context
        .mapping_schema()?;
    render(
        &info,
        &stored,
        args.json,
        &mut std::io::stdout(),
        schema.evidence(),
    )
}

/// How many mapped tags use each word of a column.
fn counts<'a>(
    stored: &'a Stored,
    cell: impl Fn(&'a kyubi_context::mapping_rules::RawMappingRow) -> &'a str,
) -> BTreeMap<&'a str, usize> {
    let mut counts = BTreeMap::new();
    for row in stored.mapped() {
        let word = cell(row);
        if !word.is_empty() {
            *counts.entry(word).or_insert(0) += 1;
        }
    }
    counts
}

/// The "is a kind of" tree of a list: roots first, children under their parent, in list order.
fn tree(terms: &[TermInfo]) -> String {
    fn branch(terms: &[TermInfo], name: &str) -> Tree<String> {
        let mut node = Tree::new(name.to_owned());
        for child in terms.iter().filter(|t| t.parent.as_deref() == Some(name)) {
            node.push(branch(terms, &child.name));
        }
        node
    }
    let mut out = String::new();
    for root in terms.iter().filter(|t| t.parent.is_none()) {
        out.push_str(&branch(terms, &root.name).to_string());
    }
    out
}

/// Prints the ontology with the usage of `stored`.
pub fn render(
    info: &OntologyInfo,
    stored: &Stored,
    json: bool,
    out: &mut dyn Write,
    policy: &EvidencePolicy,
) -> anyhow::Result<()> {
    let types = counts(stored, |r| r.equipment_class.as_str());
    let measures = counts(stored, |r| r.signal_property.as_str());
    let weights = compute_weights(info, stored, policy);
    if json {
        let rule_json = |rules: &[RuleEntry]| {
            rules
                .iter()
                .map(|r| json!({ "measure": r.measure, "defined_by": r.origin }))
                .collect::<Vec<_>>()
        };
        let machine_types: Vec<_> = info
            .machine_types
            .iter()
            .map(|t| {
                let rules = info.ontology.effective_rules(&t.name);
                let mut evidence = serde_json::Map::new();
                for (c, m, w) in weights.edges() {
                    if c == t.name {
                        evidence.insert(
                            m.to_owned(),
                            json!({
                                "theta": w.mean(),
                                "alpha": w.alpha,
                                "beta": w.beta,
                            }),
                        );
                    }
                }
                json!({
                    "name": t.name,
                    "meaning": t.description,
                    "kind_of": t.parent,
                    "synonyms": t.synonyms,
                    "used_tags": types.get(t.name.as_str()).copied().unwrap_or(0),
                    "must_have": rule_json(&rules.must_have),
                    "can_have": rule_json(&rules.can_have),
                    "cannot_have": rule_json(&rules.cannot_have),
                    "parts": rule_json(&rules.parts),
                    "evidence_weights": evidence,
                })
            })
            .collect();
        let measure_list: Vec<_> = info
            .measures
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "meaning": t.description,
                    "kind_of": t.parent,
                    "synonyms": t.synonyms,
                    "used_tags": measures.get(t.name.as_str()).copied().unwrap_or(0),
                })
            })
            .collect();
        let value = json!({
            "id": info.id,
            "version": info.version,
            "machine_types": machine_types,
            "measures": measure_list,
        });
        writeln!(out, "{}", serde_json::to_string_pretty(&value)?)?;
        return Ok(());
    }
    writeln!(out, "{} version {}", info.id, info.version)?;
    for (title, terms, used) in [
        ("Machine types", &info.machine_types, &types),
        ("Measures", &info.measures, &measures),
    ] {
        writeln!(out, "\n{title} ({}):", terms.len())?;
        write!(out, "{}", tree(terms))?;
        let mut table =
            crate::style::table(&["Name", "Meaning", "Is a kind of", "Synonyms", "Used"]);
        for t in terms {
            let used = match used.get(t.name.as_str()) {
                Some(n) => style::ok(
                    Stream::Out,
                    format!("{n} tag{}", if *n == 1 { "" } else { "s" }),
                ),
                None => style::paint(Stream::Out, Tone::Dim, "not used"),
            };
            table.add_row([
                style::paint(Stream::Out, Tone::Bold, &t.name),
                t.description.clone(),
                t.parent.clone().unwrap_or_default(),
                t.synonyms.join(", "),
                used,
            ]);
        }
        writeln!(out, "{table}")?;
    }
    writeln!(
        out,
        "\nInherited machine rules & evidence weights ({}):",
        info.machine_types.len()
    )?;
    let mut rules_table = crate::style::table(&[
        "Machine type",
        "Must have",
        "Can have",
        "Cannot have",
        "Parts",
        "Evidence weights (θ >= 0.30)",
    ]);
    for t in &info.machine_types {
        let rules = info.ontology.effective_rules(&t.name);
        rules_table.add_row([
            style::paint(Stream::Out, Tone::Bold, &t.name),
            format_inherited_rules(&t.name, &rules.must_have),
            format_inherited_rules(&t.name, &rules.can_have),
            format_inherited_rules(&t.name, &rules.cannot_have),
            format_inherited_rules(&t.name, &rules.parts),
            format_top_weights(&weights, &t.name),
        ]);
    }
    writeln!(out, "{rules_table}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use kyubi_context::mapping_rules::RawMappingRow;

    use super::*;

    fn row(class: &str, property: &str, status: &str) -> RawMappingRow {
        RawMappingRow {
            equipment_class: class.into(),
            signal_property: property.into(),
            status: status.into(),
            ..RawMappingRow::default()
        }
    }

    fn shown(json: bool) -> String {
        let stored = Stored {
            rows: vec![
                row("tank", "level", "confirmed"),
                row("tank", "temperature", "confirmed"),
                row("pump", "speed", "ignore"),
            ],
        };
        let info =
            kyubi_collector::ontology::info(Some(&kyubi_collector::ontology::test_dictionary()))
                .unwrap();
        let mut out = Vec::new();
        render(&info, &stored, json, &mut out, &EvidencePolicy::default()).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn mapped_words_show_how_often_and_the_rest_are_not_used() {
        let text = shown(false);
        let line = |word: &str| {
            text.lines()
                .find(|l| l.starts_with(&format!("| {word} ")))
                .unwrap()
                .to_owned()
        };
        assert!(line("tank").contains("2 tags"), "{text}");
        assert!(
            line("pump").contains("not used"),
            "a No row does not count: {text}"
        );
        assert!(line("reactor").contains("vessel"), "{text}");
    }

    #[test]
    fn the_tree_puts_a_kind_under_its_parent() {
        let text = shown(false);
        assert!(
            text.contains("├── vessel\n│   ├── tank\n│   ├── reactor"),
            "{text}"
        );
    }

    #[test]
    fn json_lists_every_word_with_its_count() {
        let value: serde_json::Value = serde_json::from_str(&shown(true)).unwrap();
        assert_eq!(value["id"], "ONT-001");
        let tank = value["machine_types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "tank")
            .unwrap();
        assert_eq!(tank["used_tags"], 2);
        assert_eq!(tank["synonyms"][0], "tk");
        assert!(
            tank["must_have"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["measure"] == "level"),
            "{tank}"
        );
        assert!(tank["evidence_weights"]["level"]["theta"].as_f64().unwrap() > 0.85);
    }

    #[test]
    fn inherited_rules_and_evidence_weights_are_shown() {
        let text = shown(false);
        assert!(
            text.contains("Inherited machine rules & evidence weights"),
            "{text}"
        );
        assert!(
            text.contains("vessel)"),
            "inherited rules show ancestor origin: {text}"
        );
        assert!(
            text.contains("(0.9"),
            "posterior weights appear in the table: {text}"
        );
    }
}
