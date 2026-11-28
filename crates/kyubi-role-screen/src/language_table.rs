//! Project the selected dictionary into the bounded language review table.
use kyubi_context::dictionary_pack::{ConceptGroup, Dictionary, Wording};
use kyubi_engine_api as api;
use std::{collections::BTreeMap, num::NonZeroU32};

/// Signed changes affecting each concept, kept in application order for the exact language.
pub(crate) struct Decisions<'a>(BTreeMap<NonZeroU32, Vec<&'a api::SiteWordingDecision>>);

impl<'a> Decisions<'a> {
    pub(crate) fn for_language(language: &str, changes: &'a [api::SiteWordingDecision]) -> Self {
        let mut by_id = BTreeMap::<_, Vec<_>>::new();
        for change in changes.iter().filter(|c| c.language == language) {
            for row in &change.rows {
                by_id.entry(row.id).or_default().push(change);
            }
        }
        Self(by_id)
    }
}

fn group(value: ConceptGroup) -> api::LanguageTermGroup {
    match value {
        ConceptGroup::EquipmentClass => api::LanguageTermGroup::EquipmentClass,
        ConceptGroup::SignalProperty => api::LanguageTermGroup::SignalProperty,
        ConceptGroup::Unit => api::LanguageTermGroup::Unit,
        ConceptGroup::LinkKind => api::LanguageTermGroup::LinkKind,
    }
}

pub(crate) fn wording(w: &Wording) -> api::LanguageWording {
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

fn row(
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

pub(crate) fn exact(
    dictionary: &Dictionary,
    language: &str,
    id: NonZeroU32,
    decisions: &Decisions<'_>,
) -> Option<api::LanguageReviewRow> {
    let (namespace, alias) = dictionary.concept_ids.name(id)?;
    Some(row(dictionary, language, id, namespace, alias, decisions))
}

pub(crate) fn page(
    query: &api::LanguageTermsQuery,
    revision: api::Digest,
    dictionary: Option<&Dictionary>,
    decisions: &Decisions<'_>,
) -> Result<api::LanguageTermsPage, api::Error> {
    let rows = dictionary.into_iter().flat_map(|d| {
        d.concept_ids
            .after(query.after)
            .map(move |(id, namespace, alias)| {
                row(d, &query.language, id, namespace, alias, decisions)
            })
    });
    api::LanguageTermsPage::filtered(query, revision, rows)
}

pub(crate) fn packs(
    dictionary: Option<&Dictionary>,
    catalog: &crate::site_language::SiteLanguage,
    fallback: api::LabelFallback,
) -> api::LanguagePacksView {
    let packs = dictionary
        .into_iter()
        .flat_map(|d| d.coverage_with_site_languages(catalog.registered()))
        .map(|(tag, groups)| api::LanguagePackSummary {
            language: tag.into(),
            coverage: groups
                .into_iter()
                .map(|(g, c)| api::LanguageGroupCoverage {
                    group: group(g),
                    total: c.total,
                    accepted: c.accepted,
                    proposed: c.proposed,
                })
                .collect(),
            outputs: Vec::new(),
        })
        .collect();
    api::LanguagePacksView {
        fallback,
        base_language: dictionary.and_then(|d| d.base_language.clone()),
        packs,
        revision: catalog.revision,
    }
}

/// Adjust the pack's precomputed counts only for concepts changed at this site.
pub(crate) fn site_coverage(
    dictionary: &Dictionary,
    pack: &mut api::LanguagePackSummary,
    changes: &[api::SiteWordingDecision],
) {
    let current = Decisions::for_language(&pack.language, changes);
    for id in current.0.keys().copied() {
        let Some(row) = exact(dictionary, &pack.language, id, &current) else {
            continue;
        };
        let Some(count) = pack.coverage.iter_mut().find(|c| c.group == row.group) else {
            continue;
        };
        let shipped = dictionary.wording(&pack.language, id);
        count.accepted = count.accepted - usize::from(shipped.is_some_and(|w| w.base))
            + usize::from(row.accepted.is_some());
        count.proposed = count.proposed - usize::from(shipped.is_some_and(|w| !w.base))
            + usize::from(!row.candidates.is_empty());
    }
}
