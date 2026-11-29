//! Project the selected dictionary into the bounded language review table.
use kyubi_collector::language_words::{Decisions, exact, group, row};
use kyubi_context::dictionary_pack::Dictionary;
use kyubi_engine_api as api;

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

/// Adjust the pack's precomputed counts only for concepts changed at this site.
pub(crate) fn site_coverage(
    dictionary: &Dictionary,
    pack: &mut api::LanguagePackSummary,
    changes: &[api::SiteWordingDecision],
) {
    let current = Decisions::for_language(&pack.language, changes);
    for id in current.ids() {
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
