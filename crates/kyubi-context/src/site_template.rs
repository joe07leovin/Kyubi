//! Site templates: packs (data, an open list) that start a site — a schema, naming and ontology
//! pack, the machine kinds and what they measure, typical sources and outputs, starter rules as
//! sentences (off until someone switches them on), an optional starter stack, and sample names
//! (EXAMPLE only). Read from the context folder's `templates/` and a site's own `templates/`,
//! through the same bounded discovery as every pack; a pack that fails a check is left out with
//! its reason, the others load.
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::path::Path;

/// A template's card: its picture (path data on a 16 grid) and tags, checked by the screens.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    /// Path data strings.
    #[serde(default)]
    pub icon: Vec<String>,
    /// Short words.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// A machine kind a template expects, with what it measures.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineKind {
    /// The kind, as the ontology names it.
    pub name: String,
    /// What it measures.
    pub measures: Vec<String>,
}

/// A starter rule: a sentence, drafted into a rule when someone switches it on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StarterRule {
    /// Short name.
    pub name: String,
    /// What it does, in a sentence `kyubi rules draft` takes.
    pub sentence: String,
}

/// One site template.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteTemplate {
    /// Stable id; a site's own template with a shipped id replaces it.
    pub id: String,
    /// Its name on the screens.
    pub label: String,
    /// What it starts, in one line.
    pub description: String,
    /// The schema pack it starts with; none for an empty site.
    #[serde(default)]
    pub schema: Option<String>,
    /// The naming pack it starts with.
    #[serde(default)]
    pub naming: Option<String>,
    /// The ontology (dictionary) pack it starts with.
    #[serde(default)]
    pub ontology: Option<String>,
    /// Its picture and tags.
    #[serde(default)]
    pub card: Option<Card>,
    /// Machine kinds and what they measure.
    #[serde(default)]
    pub machine_kinds: Vec<MachineKind>,
    /// Adapter package ids a site like this usually reads with.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Adapter package ids a site like this usually sends with.
    #[serde(default)]
    pub outputs: Vec<String>,
    /// Starter rules, off until switched on.
    #[serde(default)]
    pub rules: Vec<StarterRule>,
    /// Deploy starters offered with it (historian, dashboards), off by default.
    #[serde(default)]
    pub stack: Vec<String>,
    /// Sample names (EXAMPLE), to show how a value is named.
    #[serde(default)]
    pub samples: Vec<String>,
}

/// What a template may refer to: the packs and starters this Kyubi has.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// Schema pack ids.
    pub schemas: BTreeSet<String>,
    /// Naming pack ids.
    pub naming: BTreeSet<String>,
    /// Ontology (dictionary) pack ids.
    pub ontologies: BTreeSet<String>,
    /// Deploy starter ids.
    pub starters: BTreeSet<String>,
}

/// Bounds of a template pack.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Bytes read from one folder of templates.
    pub folder_bytes: NonZeroUsize,
    /// Templates in one folder.
    pub templates: NonZeroUsize,
    /// Items in any one list (kinds, measures, adapters, rules, samples).
    pub items: usize,
    /// Characters of any one text.
    pub text_chars: usize,
}

fn word(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Check one template against what this Kyubi has; `Err` names why it is left out.
pub fn check(template: &SiteTemplate, known: &Known, limits: Limits) -> Result<(), String> {
    let text = |t: &str| {
        !t.trim().is_empty()
            && t.chars().count() <= limits.text_chars
            && !t.chars().any(char::is_control)
    };
    if !word(&template.id) {
        return Err("its id is not a short lower-case word".into());
    }
    if !text(&template.label) || !text(&template.description) {
        return Err("its label or description is empty or too long".into());
    }
    let refers = |kind: &str, id: &Option<String>, set: &BTreeSet<String>| match id {
        Some(id) if !set.contains(id) => Err(format!("its {kind} pack {id} is not here")),
        _ => Ok(()),
    };
    refers("schema", &template.schema, &known.schemas)?;
    refers("naming", &template.naming, &known.naming)?;
    refers("ontology", &template.ontology, &known.ontologies)?;
    if let Some(starter) = template.stack.iter().find(|s| !known.starters.contains(*s)) {
        return Err(format!(
            "its stack names {starter}, which is not a starter here"
        ));
    }
    let lists = [
        template.machine_kinds.len(),
        template.sources.len(),
        template.outputs.len(),
        template.rules.len(),
        template.stack.len(),
        template.samples.len(),
    ];
    if lists.iter().any(|n| *n > limits.items)
        || template
            .machine_kinds
            .iter()
            .any(|k| k.measures.len() > limits.items)
    {
        return Err("a list is longer than the template limit".into());
    }
    let texts = template
        .machine_kinds
        .iter()
        .flat_map(|k| std::iter::once(&k.name).chain(&k.measures))
        .chain(template.rules.iter().flat_map(|r| [&r.name, &r.sentence]))
        .chain(&template.samples);
    if texts.into_iter().any(|t| !text(t)) {
        return Err(
            "a name, measure, rule or sample is empty, too long or has control characters".into(),
        );
    }
    if template
        .sources
        .iter()
        .chain(&template.outputs)
        .any(|a| !word(a))
    {
        return Err("a typical adapter is not a package id".into());
    }
    Ok(())
}

/// The templates of `folders`, in order: a later folder's template replaces an earlier one with
/// the same id. Returns the templates by id, and each one left out with its reason.
pub fn load(
    folders: &[&Path],
    known: &Known,
    limits: Limits,
) -> (BTreeMap<String, SiteTemplate>, Vec<(String, String)>) {
    let mut templates = BTreeMap::new();
    let mut left_out = Vec::new();
    for folder in folders {
        if !folder.is_dir() {
            continue;
        }
        let documents = match crate::pack_files::files(
            folder,
            &["toml"],
            limits.folder_bytes,
            limits.templates,
            "template",
        ) {
            Ok(documents) => documents,
            Err(e) => {
                left_out.push((folder.display().to_string(), e));
                continue;
            }
        };
        for (path, bytes) in documents {
            let name = path.display().to_string();
            let parsed = std::str::from_utf8(&bytes)
                .map_err(|_| "not UTF-8".to_owned())
                .and_then(|text| {
                    toml::from_str::<SiteTemplate>(text).map_err(|e| e.message().to_owned())
                })
                .and_then(|t| check(&t, known, limits).map(|()| t));
            match parsed {
                Ok(template) => {
                    templates.insert(template.id.clone(), template);
                }
                Err(why) => left_out.push((name, why)),
            }
        }
    }
    (templates, left_out)
}

#[cfg(test)]
mod tests;
