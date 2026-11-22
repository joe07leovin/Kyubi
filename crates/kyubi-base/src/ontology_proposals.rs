//! Words the engineers used that ONT-001 does not have, collected from `mapping import`
//! (ADR 0009). The file `ontology-proposals.jsonl` beside the stored mapping holds one line per
//! word, rewritten whole through the safe-save when a word is new or its count or example tags
//! change (files written by older versions, with several lines per word, read as before: the
//! last line of each word wins). Nothing here changes ONT-001; whoever keeps it decides.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow};
use kyubi_context::mapping_evidence::{
    EquipmentRuleKind, OntologyRuleProposal, propose_ontology_rules,
};
use kyubi_context::mapping_ontology::{Ontology, OntologyField, OntologyWarning};
use kyubi_context::mapping_rules::RawMappingRow;
use kyubi_core::TimestampMs;

use crate::channels::Channels;
use crate::cli::{OntologyProposalsArgs, OntologyRuleProposalsArgs};
use crate::style::{self, Stream, Tone};

/// The proposals file beside `store` (the stored mapping file).
pub fn file_beside(store: &Path) -> PathBuf {
    store.with_file_name("ontology-proposals.jsonl")
}

/// One proposed word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    /// The word as the engineers wrote it.
    pub word: String,
    /// `machine type` or `measures`.
    pub kind: &'static str,
    /// How many tags of the latest import that proposed it use it.
    pub count: usize,
    /// When it was first proposed.
    pub first_seen: TimestampMs,
    /// Some PLC tags that use it.
    pub examples: Vec<String>,
}

fn kind_of(field: OntologyField) -> &'static str {
    match field {
        OntologyField::EquipmentClass => "machine type",
        OntologyField::SignalProperty => "measures",
    }
}

/// The proposals in `warnings`, one per distinct word and kind, in the order first met.
/// Capture the configured example budget without changing retained proposal history.
pub fn from_warnings_with_limit(
    warnings: &[OntologyWarning],
    now: TimestampMs,
    policy: kyubi_adapter_contract::configuration::PresentationPolicy,
) -> Vec<Proposal> {
    let mut found: Vec<Proposal> = Vec::new();
    for w in warnings {
        let kind = kind_of(w.field);
        let tag = w.address.as_str().to_owned();
        match found
            .iter_mut()
            .find(|p| p.word == w.value && p.kind == kind)
        {
            Some(p) => {
                p.count += 1;
                if p.examples.len() < policy.ontology_examples.get() && !p.examples.contains(&tag) {
                    p.examples.push(tag);
                }
            }
            None => found.push(Proposal {
                word: w.value.clone(),
                kind,
                count: 1,
                first_seen: now,
                examples: vec![tag],
            }),
        }
    }
    found
}

/// Records what is new in `proposals` in `file`: a word not listed yet, or one whose count or
/// examples changed (it keeps its first-seen time). The file holds one line per word, rewritten
/// whole through the one safe-save (never appended, so it cannot grow past the words there are,
/// and a crash leaves the old list or the new one). Returns how many words were new or changed.
pub fn record(file: &Path, proposals: &[Proposal]) -> anyhow::Result<usize> {
    let mut known = list(file)?;
    let mut changed = 0;
    for p in proposals {
        match known
            .iter_mut()
            .find(|k| k.word == p.word && k.kind == p.kind)
        {
            None => {
                known.push(p.clone());
                changed += 1;
            }
            Some(k) if k.count != p.count || k.examples != p.examples => {
                *k = Proposal {
                    first_seen: k.first_seen,
                    ..p.clone()
                };
                changed += 1;
            }
            Some(_) => {}
        }
    }
    if changed == 0 {
        return Ok(0);
    }
    let mut text = String::new();
    for p in &known {
        text.push_str(
            &serde_json::json!({
                "word": p.word,
                "kind": p.kind,
                "count": p.count,
                "first_seen_ms": p.first_seen.get(),
                "examples": p.examples,
            })
            .to_string(),
        );
        text.push('\n');
    }
    kyubi_fs::save(file, text.as_bytes())
        .with_context(|| format!("cannot write {}", file.display()))?;
    Ok(changed)
}

/// The proposals in `file`, one per word and kind (its last line), in the order first proposed.
/// None if there is no file.
pub fn list(file: &Path) -> anyhow::Result<Vec<Proposal>> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", file.display())),
    };
    let mut order: Vec<(String, &'static str)> = Vec::new();
    let mut latest: BTreeMap<(String, &'static str), Proposal> = BTreeMap::new();
    for (n, line) in text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
    {
        let bad = || anyhow!("{} line {}: not a proposal", file.display(), n + 1);
        let v: serde_json::Value = serde_json::from_str(line).map_err(|_| bad())?;
        let word = v["word"].as_str().ok_or_else(bad)?.to_owned();
        let kind = match v["kind"].as_str().ok_or_else(bad)? {
            "machine type" => "machine type",
            "measures" => "measures",
            _ => return Err(bad()),
        };
        let proposal = Proposal {
            count: usize::try_from(v["count"].as_u64().ok_or_else(bad)?).map_err(|_| bad())?,
            first_seen: TimestampMs::new(v["first_seen_ms"].as_i64().ok_or_else(bad)?),
            examples: v["examples"]
                .as_array()
                .ok_or_else(bad)?
                .iter()
                .filter_map(|e| e.as_str().map(str::to_owned))
                .collect(),
            word: word.clone(),
            kind,
        };
        if latest.insert((word.clone(), kind), proposal).is_none() {
            order.push((word, kind));
        }
    }
    Ok(order
        .into_iter()
        .filter_map(|key| latest.remove(&key))
        .collect())
}

/// Runs `kyubi ontology proposals` on the terminal.
pub fn run(config: &Path, args: &OntologyProposalsArgs) -> anyhow::Result<()> {
    let file = args
        .file
        .clone()
        .unwrap_or_else(|| file_beside(&crate::state::store(config)));
    show(&file, &mut std::io::stdout())
}

/// Prints the proposals in `file`.
pub fn show(file: &Path, out: &mut dyn Write) -> anyhow::Result<()> {
    let proposals = list(file)?;
    if proposals.is_empty() {
        writeln!(out, "No proposed ontology words ({}).", file.display())?;
        return Ok(());
    }
    writeln!(
        out,
        "{} proposed ONT-001 word{} (nothing in the ontology changes by itself):",
        proposals.len(),
        if proposals.len() == 1 { "" } else { "s" }
    )?;
    let mut table = crate::style::table(&["Kind", "Word", "Tags", "First seen", "Example tags"]);
    for p in &proposals {
        table.add_row([
            p.kind.to_string(),
            style::paint(Stream::Out, Tone::Warn, format!("{} (proposed)", p.word)),
            p.count.to_string(),
            crate::log_view::time_text(p.first_seen),
            p.examples.join(", "),
        ]);
    }
    writeln!(out, "{table}")?;
    Ok(())
}

/// Runs `kyubi ontology rule-proposals` on the terminal.
pub fn run_rule_proposals(config: &Path, args: &OntologyRuleProposalsArgs) -> anyhow::Result<()> {
    let channels = if config.try_exists()? {
        Some(Channels::load(config)?)
    } else {
        None
    };
    let path = channels.as_ref().and_then(|c| c.ontology.as_ref());
    let ontology = crate::ontology::selected(path);
    let stored = crate::mapping_view::load(config)?;
    render_rule_proposals(&ontology, &stored.rows, args.json, &mut std::io::stdout())
}

/// Renders `ONT-001` rule-refinement proposals when at least two confirmed machines of a class are
/// marked `correct_as_is` on the same `must_have` or `cannot_have` rule.
pub fn render_rule_proposals(
    ontology: &Ontology,
    rows: &[RawMappingRow],
    json: bool,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    let proposals: Vec<OntologyRuleProposal> = propose_ontology_rules(ontology, rows);
    if json {
        let items: Vec<_> = proposals
            .iter()
            .map(|p| {
                let kind = match p.kind {
                    EquipmentRuleKind::MissingMustHave => "must_have",
                    EquipmentRuleKind::PresentCannotHave => "cannot_have",
                };
                serde_json::json!({
                    "equipment_class": p.equipment_class,
                    "rule_kind": kind,
                    "measure": p.measure,
                    "confirmed_machines": p.total_machines,
                    "correct_as_is_machines": p.excepted_machines,
                    "notes": p.notes,
                })
            })
            .collect();
        writeln!(out, "{}", serde_json::to_string_pretty(&items)?)?;
        return Ok(());
    }
    if proposals.is_empty() {
        writeln!(
            out,
            "No proposed ONT-001 rule changes (fewer than 2 confirmed machines marked correct_as_is on the same rule)."
        )?;
        return Ok(());
    }
    writeln!(
        out,
        "{} proposed ONT-001 rule refinement{} (nothing in ONT-001 changes by itself):",
        proposals.len(),
        if proposals.len() == 1 { "" } else { "s" }
    )?;
    let mut table = crate::style::table(&[
        "Class",
        "Rule",
        "Measure",
        "Confirmed machines",
        "Correct as is",
        "Notes",
    ]);
    for p in &proposals {
        let rule_label = match p.kind {
            EquipmentRuleKind::MissingMustHave => "relax must_have -> can_have",
            EquipmentRuleKind::PresentCannotHave => "relax cannot_have -> can_have",
        };
        table.add_row([
            style::paint(Stream::Out, Tone::Bold, &p.equipment_class),
            style::paint(Stream::Out, Tone::Warn, rule_label),
            p.measure.clone(),
            p.total_machines.to_string(),
            p.excepted_machines.to_string(),
            if p.notes.is_empty() {
                "-".to_owned()
            } else {
                p.notes.join("; ")
            },
        ]);
    }
    writeln!(out, "{table}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use kyubi_context::mapping_evidence::{RULE_ANSWER_COLUMN, RULE_NOTE_COLUMN};

    use super::*;

    fn row_with_exception(
        equipment: &str,
        class: &str,
        measure: &str,
        answer: &str,
        note: &str,
    ) -> RawMappingRow {
        let mut r = RawMappingRow {
            equipment: equipment.into(),
            equipment_class: class.into(),
            signal: measure.into(),
            signal_property: measure.into(),
            status: "confirmed".into(),
            ..RawMappingRow::default()
        };
        r.set_cell(RULE_ANSWER_COLUMN, answer.to_owned());
        r.set_cell(RULE_NOTE_COLUMN, note.to_owned());
        r
    }

    #[test]
    fn rule_proposals_renders_table_and_json_when_two_machines_agree() {
        let ontology = crate::ontology::shipped();
        let rows = vec![
            row_with_exception(
                "TK-101",
                "tank",
                "temperature",
                "Correct as is",
                "sight glass",
            ),
            row_with_exception(
                "TK-102",
                "tank",
                "temperature",
                "Correct as is",
                "no LT fitted",
            ),
        ];
        let mut text_out = Vec::new();
        render_rule_proposals(&ontology, &rows, false, &mut text_out).unwrap();
        let text = String::from_utf8(text_out).unwrap();
        assert!(text.contains("tank"), "{text}");
        assert!(text.contains("must_have ->"), "{text}");
        assert!(text.contains("sight glass"), "{text}");

        let mut json_out = Vec::new();
        render_rule_proposals(&ontology, &rows, true, &mut json_out).unwrap();
        let val: serde_json::Value = serde_json::from_slice(&json_out).unwrap();
        let arr = val.as_array().unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["equipment_class"], "tank");
        assert_eq!(arr[0]["rule_kind"], "must_have");
        assert_eq!(arr[0]["measure"], "level");
        assert_eq!(arr[0]["confirmed_machines"], 2);
        assert_eq!(arr[0]["correct_as_is_machines"], 2);
    }
}
