//! From profiles to proposals: gather each tag's numbers, run the clue makers, weigh.
use crate::Profiler;
use kyubi_context::behaviour::{
    Subject,
    clues::make,
    pattern_pack::Patterns,
    unit_pack::Units,
    weigh::{Prior, Proposal, Trust, weigh},
};
use std::collections::BTreeMap;

/// One tag to name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tag {
    /// Device identity, as sealed.
    pub device: String,
    /// Address, as sealed.
    pub address: String,
    /// The source's own name; used for its stem and shown when a reason names the tag.
    pub name: String,
    /// Cells a person has confirmed, by column.
    pub known: BTreeMap<String, String>,
}

/// Proposals for `tags`, in order. Tags are compared only inside their candidate groups, so
/// the cost grows with the largest group, not with the square of the tag count.
pub fn propose(
    profiler: &Profiler,
    patterns: &Patterns,
    units: &Units,
    tags: &[Tag],
    prior: &Prior<'_>,
    trust: &Trust,
    now_ms: i64,
) -> Vec<Proposal> {
    let subjects: Vec<Subject> = tags
        .iter()
        .map(|tag| Subject {
            id: if tag.name.is_empty() {
                tag.address.clone()
            } else {
                tag.name.clone()
            },
            group: patterns.group_key(&tag.device, &tag.address, &tag.name),
            known: tag.known.clone(),
            observed: profiler.observed(&tag.device, &tag.address, now_ms),
        })
        .collect();
    make(patterns, units, &subjects, prior)
        .iter()
        .zip(&subjects)
        .map(|(findings, subject)| weigh(patterns, findings, &subject.known, prior, trust))
        .collect()
}
