//! When each label took effect, proven by the definitions log (docs/designs/thesaurus.md, "When a
//! label took effect"). Whenever the label of a meaning in a language changes, for any cause
//! (the site's decision, a pack installed or upgraded, the first load), the collector seals one
//! `LabelInForce` record at that moment: the new label, its cause and its time. A label's time
//! is that record's, never a guess. Only what changes is sealed: a label already in force seals
//! nothing, so a restart re-uses the records sealed before.

use anyhow::{Result, anyhow};
use kyubi_context::label_record::{LabelCause, LabelInForce};
use kyubi_context_contract::ConceptLabel;
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::Path;

/// A label's meaning and language.
pub type Key = (NonZeroU32, Option<String>);

/// Each meaning and language's label in force, by the records sealed so far, in log order.
///
/// # Errors
/// The log cannot be read, or a label record is damaged (refused, never guessed).
pub fn replay(config: &Path, page: kyubi_core::Limit) -> Result<BTreeMap<Key, LabelInForce>> {
    let mut held = BTreeMap::new();
    for row in crate::definitions_log::read(config, page)? {
        let Some(opened) = row.record().open::<LabelInForce>() else {
            continue;
        };
        let record =
            opened.map_err(|e| anyhow!("a label record in the definitions log is damaged: {e}"))?;
        fold(&mut held, record);
    }
    Ok(held)
}

/// A record moves its label only when it changes it: a copy of the label in force (two hosts
/// sealing one change) keeps the first one's time.
fn fold(held: &mut BTreeMap<Key, LabelInForce>, record: LabelInForce) {
    let key = (record.concept, record.language.clone());
    if held.get(&key).is_some_and(|now| same(now, &record)) {
        return;
    }
    held.insert(key, record);
}

fn same(held: &LabelInForce, label: &LabelInForce) -> bool {
    held.text == label.text && held.source == label.source
}

/// When each of `labels` took effect, by meaning and language: the time of its label-in-force
/// record. A label not in force yet is sealed now, at `now_ms` (never before the record it
/// follows), with its cause: the first load when no label of its meaning was sealed yet, else
/// `cause` says it. The check and the seal hold the log's writer, so one change is one record.
///
/// # Errors
/// The log cannot be read or written, or a record is damaged.
pub fn seal(
    log: &crate::definitions_log::Writing,
    page: kyubi_core::Limit,
    labels: &[ConceptLabel],
    cause: impl Fn(&ConceptLabel) -> LabelCause,
    now_ms: i64,
) -> Result<BTreeMap<Key, i64>> {
    log.seal_if(
        || {
            let mut held = replay(log.config(), page)?;
            let mut records = Vec::new();
            for label in labels {
                let key = (label.concept, label.language.clone());
                let record = LabelInForce {
                    concept: label.concept,
                    language: label.language.clone(),
                    text: label.text.clone(),
                    source: label.source,
                    // The first load only when Kyubi knew no label of the meaning yet: a
                    // meaning newly worded in a language came into force by its cause.
                    cause: if held.keys().any(|(concept, _)| *concept == label.concept) {
                        cause(label)
                    } else {
                        LabelCause::FirstLoad
                    },
                    at_ms: held
                        .get(&key)
                        .map_or(now_ms, |before| now_ms.max(before.at_ms)),
                };
                if held.get(&key).is_some_and(|now| same(now, &record)) {
                    continue;
                }
                records.push(kyubi_core::Record::of(&record)?);
                held.insert(key, record);
            }
            let times = labels
                .iter()
                .filter_map(|label| {
                    let key = (label.concept, label.language.clone());
                    let at = held.get(&key)?.at_ms;
                    Some((key, at))
                })
                .collect();
            Ok((records, times))
        },
        |e| e,
    )
}

/// Why `label` would change in `dictionary` now: the site's decision when its words are the
/// site's (a language's label that is not the one the packs ship), else the packs.
pub fn cause_in(
    dictionary: &kyubi_context::dictionary_pack::Dictionary,
) -> impl Fn(&ConceptLabel) -> LabelCause + '_ {
    use kyubi_context_contract::LabelSource;
    move |label| match (label.source, label.language.as_deref()) {
        (LabelSource::Output | LabelSource::Site, Some(tag))
            if dictionary
                .wording(tag, label.concept)
                .is_none_or(|shipped| shipped.label != label.text) =>
        {
            LabelCause::SiteDecision
        }
        _ => LabelCause::Pack,
    }
}

#[cfg(test)]
#[path = "labels_in_force_tests.rs"]
mod tests;
