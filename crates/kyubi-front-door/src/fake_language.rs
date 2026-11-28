//! A small simulated vocabulary with the same evidence and pagination contract as a site.
use kyubi_engine_api::*;
use std::num::NonZeroU32;

fn fixture() -> Result<Vec<LanguageTermView>, Error> {
    serde_json::from_str(include_str!("../../../testdata/language-table.json"))
        .map_err(|_| Error::Unavailable)
}

pub(crate) fn exact(language: &str, id: NonZeroU32) -> Result<LanguageTermView, Error> {
    let wording = fixture()?
        .into_iter()
        .find(|r| r.language == language && r.id == id)
        .and_then(|r| r.wording);
    Ok(LanguageTermView {
        language: language.into(),
        id,
        wording,
    })
}

pub(crate) fn page(query: &LanguageTermsQuery) -> Result<LanguageTermsPage, Error> {
    let fixture = fixture()?;
    let mut rows: Vec<_> = fixture
        .iter()
        .filter_map(|r| {
            let base = r.wording.as_ref().filter(|w| w.base)?;
            let wording = fixture
                .iter()
                .find(|t| t.id == r.id && t.language == query.language)
                .and_then(|t| t.wording.clone());
            Some(LanguageReviewRow::from_pack(
                r.id,
                base.group,
                base.label.clone(),
                wording,
            ))
        })
        .collect();
    rows.sort_by_key(|r| r.id);
    Ok(LanguageTermsPage::filtered(query, rows.into_iter()))
}

pub(crate) fn packs() -> Result<LanguagePacksView, Error> {
    use std::collections::{BTreeMap, BTreeSet};
    let rows = fixture()?;
    let mut ids = BTreeMap::<_, BTreeSet<_>>::new();
    let mut counts = BTreeMap::<_, BTreeMap<_, (usize, usize)>>::new();
    for row in &rows {
        let language = counts.entry(&row.language).or_default();
        if let Some(wording) = &row.wording {
            ids.entry(wording.group).or_default().insert(row.id);
            let (accepted, proposed) = language.entry(wording.group).or_default();
            if wording.base {
                *accepted += 1;
            } else {
                *proposed += 1;
            }
        }
    }
    Ok(LanguagePacksView {
        packs: counts
            .into_iter()
            .map(|(tag, counts)| LanguagePackSummary {
                language: tag.clone(),
                outputs: Vec::new(),
                coverage: ids
                    .iter()
                    .map(|(&group, ids)| {
                        let (accepted, proposed) = counts.get(&group).copied().unwrap_or_default();
                        LanguageGroupCoverage {
                            group,
                            total: ids.len(),
                            accepted,
                            proposed,
                        }
                    })
                    .collect(),
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn page_matches_wire_fixture_and_resumes_without_repeating_rows() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../web/src/api/contract.json")).unwrap();
        let LookQuery::LanguageTerms(mut query) =
            serde_json::from_value(fixture["language_terms_query"].clone()).unwrap()
        else {
            panic!("expected language terms")
        };
        assert_eq!(
            serde_json::to_value(page(&query).unwrap()).unwrap(),
            fixture["language_terms"]
        );
        query.search = None;
        query.state = LanguageReviewFilter::All;
        let first = page(&query).unwrap();
        query.after = first.next;
        let second = page(&query).unwrap();
        assert!(second.items[0].id > first.items[0].id);
        query.state = LanguageReviewFilter::Accepted;
        assert!(page(&query).unwrap().items.is_empty());
    }
}
