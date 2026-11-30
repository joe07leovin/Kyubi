//! Site wording shared by language review, source naming and output rendering.
use kyubi_context::dictionary_pack::{ConceptGroup, Dictionary, Wording};
use kyubi_engine_api as api;
use std::{collections::BTreeMap, num::NonZeroU32};

/// Signed changes affecting each concept, kept in application order for the exact language.
pub struct Decisions<'a>(BTreeMap<NonZeroU32, Vec<&'a api::SiteWordingDecision>>);

impl<'a> Decisions<'a> {
    /// Index signed changes in application order for one tag.
    pub fn for_language(language: &str, changes: &'a [api::SiteWordingDecision]) -> Self {
        let mut by_id = BTreeMap::<_, Vec<_>>::new();
        for change in changes.iter().filter(|c| c.language == language) {
            for row in &change.rows {
                by_id.entry(row.id).or_default().push(change);
            }
        }
        Self(by_id)
    }
    /// Concepts affected by at least one decision.
    pub fn ids(&self) -> impl Iterator<Item = NonZeroU32> + '_ {
        self.0.keys().copied()
    }
    /// When each concept's wording took effect: the signed time of its last decision.
    pub fn signed_at(&self) -> BTreeMap<NonZeroU32, i64> {
        self.0
            .iter()
            .filter_map(|(id, changes)| Some((*id, changes.last()?.signed.at_ms)))
            .collect()
    }
}

/// Review group corresponding to a dictionary namespace.
pub fn group(value: ConceptGroup) -> api::LanguageTermGroup {
    match value {
        ConceptGroup::EquipmentClass => api::LanguageTermGroup::EquipmentClass,
        ConceptGroup::SignalProperty => api::LanguageTermGroup::SignalProperty,
        ConceptGroup::Unit => api::LanguageTermGroup::Unit,
        ConceptGroup::LinkKind => api::LanguageTermGroup::LinkKind,
    }
}

fn wording(w: &Wording) -> api::LanguageWording {
    api::LanguageWording {
        group: group(w.group),
        label: w.label.clone(),
        synonyms: w.synonyms.clone(),
        back: w.back.clone(),
        base: w.base,
        provenance: w
            .provenance
            .iter()
            .map(|s| api::LanguageEvidence {
                source: s.source.clone(),
                source_id: s.source_id.clone(),
                version: s.version.clone(),
                licence: s.licence.clone(),
            })
            .collect(),
    }
}

/// Project a dictionary entry and its signed wording changes.
pub fn row(
    dictionary: &Dictionary,
    language: &str,
    id: NonZeroU32,
    namespace: ConceptGroup,
    alias: &str,
    decisions: &Decisions<'_>,
) -> api::LanguageReviewRow {
    let base_label = dictionary
        .base_wording(id)
        .map_or(alias, |w| w.label.as_str());
    let mut row = api::LanguageReviewRow::from_pack(
        id,
        group(namespace),
        base_label.into(),
        dictionary.wording(language, id).map(wording),
    );
    for decision in decisions.0.get(&id).into_iter().flatten() {
        decision.project(language, &mut row);
    }
    row
}

/// Project the current wording for an exact permanent concept identifier.
pub fn exact(
    dictionary: &Dictionary,
    language: &str,
    id: NonZeroU32,
    decisions: &Decisions<'_>,
) -> Option<api::LanguageReviewRow> {
    let (namespace, alias) = dictionary.concept_ids.name(id)?;
    Some(row(dictionary, language, id, namespace, alias, decisions))
}
