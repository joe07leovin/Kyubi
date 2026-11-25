use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize)]
pub struct Reading {
    pub kind: String,
    pub path: Vec<String>,
    pub measure: String,
    pub sort: String,
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub operation: String,
    pub target: String,
}

pub struct Thing {
    pub names: Vec<String>,
    pub kind: String,
    pub readings: Vec<Reading>,
    pub relations: Vec<(Vec<String>, usize)>,
}

#[derive(Serialize)]
pub struct Slice {
    pub readings: BTreeSet<Reading>,
    pub kinds: BTreeSet<String>,
    pub names: BTreeSet<String>,
    pub settings: BTreeSet<String>,
    pub actions: BTreeSet<Action>,
    /// Files the person attached to this sentence: context, never instructions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub documents: Vec<kyubi_role_interface::AskDocument>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub sentence_bytes: usize,
    pub slice_bytes: usize,
    pub items: usize,
    pub relation_steps: usize,
    pub request_bytes: usize,
    pub response_bytes: usize,
    pub document_depth: usize,
    pub timeout_seconds: u64,
    pub retries: u16,
    /// Longest reason Kyubi's check gives back for a refused draft, in characters.
    #[serde(default = "reason_chars")]
    pub reason_chars: usize,
    /// Longest refusal reason kept from a provider, in characters.
    #[serde(default = "cannot_chars")]
    pub cannot_chars: usize,
    /// The most approved rules of the site sent as examples with a sentence.
    #[serde(default = "three")]
    pub examples: usize,
}

fn three() -> usize {
    3
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

/// The site's whole slice (every thing with a kind), the same for every sentence so a provider
/// can cache it per site. When the whole site is over the slice limits, the sentence's slice.
pub fn site(
    sentence: &str,
    things: &[Thing],
    aliases: &BTreeMap<String, String>,
    settings: BTreeSet<String>,
    actions: BTreeSet<Action>,
    limits: &Limits,
) -> Result<Slice> {
    check_sentence(sentence, limits)?;
    match collect(things, |_| true, settings.clone(), actions.clone(), limits) {
        Ok(slice) => Ok(slice),
        Err(_) => select(sentence, things, aliases, settings, actions, limits),
    }
}

fn check_sentence(sentence: &str, limits: &Limits) -> Result<()> {
    if sentence.trim().is_empty() || sentence.len() > limits.sentence_bytes {
        bail!("Enter a sentence within the configured byte limit");
    }
    if sentence.chars().any(char::is_control) {
        bail!("The sentence contains a control character");
    }
    Ok(())
}

pub fn select(
    sentence: &str,
    things: &[Thing],
    aliases: &BTreeMap<String, String>,
    settings: BTreeSet<String>,
    actions: BTreeSet<Action>,
    limits: &Limits,
) -> Result<Slice> {
    check_sentence(sentence, limits)?;
    let query = words(sentence).collect::<Vec<_>>();
    let matches = |name: &str| {
        let name = words(name).collect::<Vec<_>>();
        // A plural in the sentence names the kind too ("pumps", "boxes").
        let same = |said: &String, word: &String| {
            said == word
                || said
                    .strip_suffix('s')
                    .is_some_and(|stem| stem == word || stem.strip_suffix('e') == Some(word))
        };
        !name.is_empty()
            && query
                .windows(name.len())
                .any(|part| part.iter().zip(&name).all(|(said, word)| same(said, word)))
    };
    let matched_kinds = aliases
        .iter()
        .filter(|(alias, _)| matches(alias))
        .map(|(_, kind)| kind.as_str())
        .collect::<BTreeSet<_>>();
    let slice = collect(
        things,
        |thing| {
            matches(&thing.kind)
                || thing.names.iter().any(|name| matches(name))
                || matched_kinds.contains(thing.kind.to_lowercase().as_str())
        },
        settings,
        actions,
        limits,
    );
    match slice {
        Ok(slice) if slice.kinds.is_empty() => {
            bail!("No thing or kind was found for: {}", query.join(", "))
        }
        other => other,
    }
}

/// The things `chosen` picks, with their readings and bounded relations, within the limits.
fn collect(
    things: &[Thing],
    chosen: impl Fn(&Thing) -> bool,
    settings: BTreeSet<String>,
    actions: BTreeSet<Action>,
    limits: &Limits,
) -> Result<Slice> {
    let mut slice = Slice {
        readings: BTreeSet::new(),
        kinds: BTreeSet::new(),
        names: BTreeSet::new(),
        settings,
        actions,
        documents: Vec::new(),
    };
    for (index, thing) in things.iter().enumerate() {
        if thing.kind.is_empty() || !chosen(thing) {
            continue;
        }
        slice.kinds.insert(thing.kind.clone());
        slice.names.extend(thing.names.iter().cloned());
        check_items(&slice, limits)?;
        let mut pending = vec![(index, Vec::new(), 0)];
        while let Some((index, path, depth)) = pending.pop() {
            let thing_at = things
                .get(index)
                .ok_or_else(|| anyhow::anyhow!("Invalid site relation"))?;
            for reading in &thing_at.readings {
                let mut reading = reading.clone();
                reading.kind.clone_from(&thing.kind);
                reading.path.splice(..0, path.iter().cloned());
                slice.readings.insert(reading);
                check_items(&slice, limits)?;
            }
            if depth < limits.relation_steps.min(2) {
                for (relation, target) in &thing_at.relations {
                    if pending.len() >= limits.items {
                        bail!("The matching site context exceeds its configured item limit");
                    }
                    let mut next = path.clone();
                    next.extend(relation.iter().cloned());
                    pending.push((*target, next, depth + 1));
                }
            }
        }
    }
    check_items(&slice, limits)?;
    if kyubi_json::encode_bounded(&slice, limits.slice_bytes).is_err() {
        bail!("The matching site context exceeds its configured byte limit");
    }
    Ok(slice)
}

fn check_items(slice: &Slice, limits: &Limits) -> Result<()> {
    if slice.readings.len()
        + slice.kinds.len()
        + slice.names.len()
        + slice.settings.len()
        + slice.actions.len()
        > limits.items
    {
        bail!("The matching site context exceeds its configured item limit");
    }
    Ok(())
}

/// Today's default: a refused draft's reason, in characters.
fn reason_chars() -> usize {
    300
}

/// Today's default: a provider's refusal reason, in characters.
fn cannot_chars() -> usize {
    240
}
