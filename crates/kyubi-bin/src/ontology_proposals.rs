//! Words the engineers used that ONT-001 does not have, collected from `mapping import`
//! (ADR 0009). The file `ontology-proposals.jsonl` beside the stored mapping is append only: a
//! word is added the first time, and again only when its count or example tags change. Reading
//! takes the last line of each word. Nothing here changes ONT-001; whoever keeps it decides.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow};
use kyubi_core::TimestampMs;
use kyubi_core::mapping_ontology::{OntologyField, OntologyWarning};
use kyubi_core::mapping_prefill::tag_of_address;

use crate::cli::OntologyProposalsArgs;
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
    policy: kyubi_core::configuration::PresentationPolicy,
) -> Vec<Proposal> {
    let mut found: Vec<Proposal> = Vec::new();
    for w in warnings {
        let kind = kind_of(w.field);
        let tag = tag_of_address(&w.address).to_owned();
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

/// Appends what is new in `proposals` to `file`: a word not listed yet, or one whose count or
/// examples differ from its last line (which keeps its first-seen time). Returns how many lines
/// were added.
pub fn record(file: &Path, proposals: &[Proposal]) -> anyhow::Result<usize> {
    let known = list(file)?;
    let fresh: Vec<Proposal> = proposals
        .iter()
        .filter_map(
            |p| match known.iter().find(|k| k.word == p.word && k.kind == p.kind) {
                None => Some(p.clone()),
                Some(k) if k.count != p.count || k.examples != p.examples => Some(Proposal {
                    first_seen: k.first_seen,
                    ..p.clone()
                }),
                Some(_) => None,
            },
        )
        .collect();
    if fresh.is_empty() {
        return Ok(0);
    }
    let mut text = String::new();
    for p in &fresh {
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
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .with_context(|| format!("cannot open {}", file.display()))?;
    out.write_all(text.as_bytes())
        .and_then(|()| out.sync_data())
        .with_context(|| format!("cannot write {}", file.display()))?;
    Ok(fresh.len())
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
