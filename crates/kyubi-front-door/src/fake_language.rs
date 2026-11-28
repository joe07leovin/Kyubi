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
