//! Project the selected dictionary into the bounded language review table.
use kyubi_context::dictionary_pack::{ConceptGroup, Dictionary, Wording};
use kyubi_engine_api as api;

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

pub(crate) fn page(
    query: &api::LanguageTermsQuery,
    dictionary: Option<&Dictionary>,
) -> api::LanguageTermsPage {
    let rows = dictionary.into_iter().flat_map(|d| {
        d.concept_ids
            .after(query.after)
            .map(move |(id, namespace, alias)| {
                let base_label = d.base_wording(id).map_or(alias, |w| w.label.as_str());
                api::LanguageReviewRow::from_pack(
                    id,
                    group(namespace),
                    base_label.into(),
                    d.wording(&query.language, id).map(wording),
                )
            })
    });
    api::LanguageTermsPage::filtered(query, rows)
}

pub(crate) fn packs(dictionary: Option<&Dictionary>) -> api::LanguagePacksView {
    let packs = dictionary
        .into_iter()
        .flat_map(|d| d.language_coverage())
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
    api::LanguagePacksView { packs }
}
