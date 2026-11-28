//! A small simulated vocabulary with the same evidence and pagination contract as a site.
use kyubi_engine_api::*;
use std::num::NonZeroU32;

fn fixture() -> Result<Vec<LanguageTermView>, Error> {
    serde_json::from_str(include_str!("../../../testdata/language-table.json"))
        .map_err(|_| Error::Unavailable)
}

#[derive(Default)]
pub(crate) struct Languages {
    decisions: Vec<SiteWordingDecision>,
    reviews: std::collections::BTreeMap<[u8; 32], (Caller, Digest, SiteWordingDecision, i64)>,
}

impl Languages {
    fn rows(&self, fixture: &[LanguageTermView], tag: &str) -> Vec<LanguageReviewRow> {
        let mut rows: Vec<_> = fixture
            .iter()
            .filter_map(|term| {
                let base = term.wording.as_ref().filter(|w| w.base)?;
                let wording = fixture
                    .iter()
                    .find(|t| t.language == tag && t.id == term.id)
                    .and_then(|t| t.wording.clone());
                let mut row =
                    LanguageReviewRow::from_pack(term.id, base.group, base.label.clone(), wording);
                for decision in &self.decisions {
                    decision.project(tag, &mut row);
                }
                Some(row)
            })
            .collect();
        rows.sort_by_key(|r| r.id);
        rows
    }

    fn revision(&self, fixture: &[LanguageTermView]) -> Result<Digest, Error> {
        use sha2::{Digest as _, Sha256};
        let base = LanguageTermView::revision(fixture)?;
        if self.decisions.is_empty() {
            return Ok(base);
        }
        let bytes = serde_json::to_vec(&(base, &self.decisions)).map_err(|_| Error::Unavailable)?;
        Ok(Digest(kyubi_core::Hash32::from_bytes(
            Sha256::digest(bytes).into(),
        )))
    }

    pub(crate) fn page(&self, query: &LanguageTermsQuery) -> Result<LanguageTermsPage, Error> {
        let fixture = fixture()?;
        LanguageTermsPage::filtered(
            query,
            self.revision(&fixture)?,
            self.rows(&fixture, &query.language).into_iter(),
        )
    }

    pub(crate) fn exact(&self, language: &str, id: NonZeroU32) -> Result<LanguageTermView, Error> {
        let wording = self
            .rows(&fixture()?, language)
            .into_iter()
            .find(|row| row.id == id)
            .and_then(|row| row.accepted.or_else(|| row.candidates.into_iter().next()));
        Ok(LanguageTermView {
            language: language.into(),
            id,
            wording,
        })
    }

    pub(crate) fn packs(&self) -> Result<LanguagePacksView, Error> {
        use std::collections::{BTreeMap, BTreeSet};
        let fixture = fixture()?;
        let mut packs = Vec::new();
        for tag in fixture.iter().map(|r| &r.language).collect::<BTreeSet<_>>() {
            let mut groups = BTreeMap::new();
            for row in self.rows(&fixture, tag) {
                let count = groups.entry(row.group).or_insert(LanguageGroupCoverage {
                    group: row.group,
                    accepted: 0,
                    proposed: 0,
                    total: 0,
                });
                count.total += 1;
                count.accepted += usize::from(row.accepted.is_some());
                count.proposed += usize::from(!row.candidates.is_empty());
            }
            packs.push(LanguagePackSummary {
                language: tag.clone(),
                coverage: groups.into_values().collect(),
                outputs: vec![],
            });
        }
        Ok(LanguagePacksView { packs })
    }

    pub(crate) fn review(
        &mut self,
        caller: &Caller,
        base: Digest,
        decision: &LanguageDecision,
        settings: crate::fake_plant::PlantSettings,
    ) -> Result<ReviewResult, Error> {
        use sha2::{Digest as _, Sha256};
        let person = caller.person.as_ref().ok_or(Error::Unauthorized)?;
        let fixture = fixture()?;
        if base != self.revision(&fixture)? {
            return Err(Error::Conflict);
        }
        if !fixture.iter().any(|r| r.language == decision.language()) {
            return Err(Error::NotFound);
        }
        let rows = self.rows(&fixture, decision.language());
        let resolved = decision.resolve(
            ReadBudget {
                items: settings.page_items,
                bytes: settings.cell_bytes,
                calls: settings.jobs,
            },
            |id| {
                rows.binary_search_by_key(&id, |r| r.id)
                    .ok()
                    .map(|i| rows[i].clone())
            },
        )?;
        let signed = SiteWordingDecision {
            language: decision.language().into(),
            rows: resolved,
            refused: matches!(decision, LanguageDecision::LanguageRefuse { .. }),
            signed: WordingAcceptance {
                by: person.as_str().into(),
                at_ms: settings.at_ms,
            },
        };
        let bytes = serde_json::to_vec(&("languages", caller, base, decision))
            .map_err(|_| Error::Unavailable)?;
        let key: [u8; 32] = Sha256::digest(bytes).into();
        if !self.reviews.contains_key(&key) && self.reviews.len() >= settings.jobs.get() {
            return Err(Error::TryLater);
        }
        let expires = settings
            .at_ms
            .saturating_add(i64::try_from(settings.review_ms.get()).unwrap_or(i64::MAX));
        self.reviews
            .insert(key, (caller.clone(), base, signed, expires));
        Ok(ReviewResult::Ready(Review {
            digest: Digest(kyubi_core::Hash32::from_bytes(key)),
            expires_at_ms: expires,
            approval_required: false,
            command_id: None,
        }))
    }

    pub(crate) fn apply(
        &mut self,
        caller: &Caller,
        apply: &Apply,
        now: i64,
    ) -> Result<Option<Progress>, Error> {
        let key = apply.digest.0.as_bytes();
        let Some((owner, _, _, expires)) = self.reviews.get(key) else {
            return Ok(None);
        };
        if owner != caller || !apply.approvals.is_empty() || now >= *expires {
            return Err(Error::UnknownReview);
        }
        let (_, base, mut change, _) = self.reviews.remove(key).ok_or(Error::UnknownReview)?;
        if base != self.revision(&fixture()?)? {
            return Ok(Some(Progress::Failed {
                error: Error::Conflict,
            }));
        }
        change.signed.at_ms = now;
        self.decisions.push(change);
        Ok(Some(Progress::Complete { result: None }))
    }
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
            serde_json::to_value(Languages::default().page(&query).unwrap()).unwrap(),
            fixture["language_terms"]
        );
        query.search = None;
        query.state = LanguageReviewFilter::All;
        let first = Languages::default().page(&query).unwrap();
        query.after = first.next;
        let second = Languages::default().page(&query).unwrap();
        assert!(second.items[0].id > first.items[0].id);
        query.state = LanguageReviewFilter::Accepted;
        assert!(Languages::default().page(&query).unwrap().items.is_empty());
    }
}
