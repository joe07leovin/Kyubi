//! A small simulated vocabulary with the same evidence and pagination contract as a site.
use kyubi_engine_api::*;
use std::num::NonZeroU32;

fn fixture() -> Result<Vec<LanguageTermView>, Error> {
    serde_json::from_str(include_str!("../../../testdata/language-table.json"))
        .map_err(|_| Error::Unavailable)
}

#[derive(Default)]
pub(crate) struct Languages {
    registrations: std::collections::BTreeMap<String, WordingAcceptance>,
    decisions: Vec<SiteWordingDecision>,
    reviews: std::collections::BTreeMap<[u8; 32], (Caller, Digest, SiteLanguageChange, i64)>,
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
        if self.decisions.is_empty() && self.registrations.is_empty() {
            return Ok(base);
        }
        let bytes = serde_json::to_vec(&(base, &self.registrations, &self.decisions))
            .map_err(|_| Error::Unavailable)?;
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
        for tag in fixture
            .iter()
            .map(|r| &r.language)
            .chain(self.registrations.keys())
            .collect::<BTreeSet<_>>()
        {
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
        Ok(LanguagePacksView {
            base_language: fixture
                .iter()
                .find(|term| term.wording.as_ref().is_some_and(|w| w.base))
                .map(|term| term.language.clone()),
            fallback: LabelFallback::shipped()?,
            packs,
            revision: self.revision(&fixture)?,
        })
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
        let tag = decision.language();
        let installed = self
            .registrations
            .keys()
            .map(String::as_str)
            .chain(fixture.iter().map(|r| r.language.as_str()))
            .any(|known| decision.matches_registered_tag(known));
        let rows = self.rows(&fixture, tag);
        let signed = decision.resolve_site(
            installed,
            ReadBudget {
                items: settings.page_items,
                bytes: settings.cell_bytes,
                calls: settings.jobs,
            },
            WordingAcceptance {
                by: person.as_str().into(),
                at_ms: settings.at_ms,
            },
            |id| {
                rows.binary_search_by_key(&id, |r| r.id)
                    .ok()
                    .map(|i| rows[i].clone())
            },
        )?;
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
        let (_, base, change, _) = self.reviews.remove(key).ok_or(Error::UnknownReview)?;
        if base != self.revision(&fixture()?)? {
            return Ok(Some(Progress::Failed {
                error: Error::Conflict,
            }));
        }
        match change {
            SiteLanguageChange::Register {
                language,
                mut signed,
            } => {
                signed.at_ms = now;
                self.registrations.insert(language, signed);
            }
            SiteLanguageChange::Wording(mut change) => {
                change.signed.at_ms = now;
                self.decisions.push(change);
            }
        }
        Ok(Some(Progress::Complete { result: None }))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[tokio::test]
    async fn adding_a_regional_tag_requires_apply_and_starts_with_empty_coverage() {
        let config = crate::fake::FakeSettings::bundled().unwrap();
        let budget = ReadBudget {
            items: config.page_items,
            calls: config.jobs,
            bytes: config.cell_bytes,
        };
        let engine = crate::fake::FakeEngine::new(config).unwrap();
        let caller = Caller {
            person: Some(Name::new("translator").unwrap()),
            role: None,
        };
        let packs = || engine.look(&caller, LookQuery::LanguagePacks {}, budget);
        let LookReply::LanguagePacks(before) = packs().await.unwrap() else {
            panic!("expected catalog")
        };
        let mut change = ContextChange {
            resource: ContextResource::Model,
            candidate: Artifact {
                id: Name::new("languages").unwrap(),
                digest: before.revision,
            },
            language: Some(LanguageDecision::LanguageAdd {
                language: "de-CH".into(),
            }),
            edit: None,
            relationship: None,
            register: None,
        };
        let ReviewResult::Ready(review) = Context::review(engine.as_ref(), &caller, change.clone())
            .await
            .unwrap()
        else {
            panic!("expected ready review")
        };
        assert_eq!(
            packs().await.unwrap(),
            LookReply::LanguagePacks(before.clone())
        );
        Context::apply(
            engine.as_ref(),
            &caller,
            Apply {
                digest: review.digest,
                approvals: vec![],
            },
        )
        .await
        .unwrap();
        let LookReply::LanguagePacks(after) = packs().await.unwrap() else {
            panic!("expected updated catalog")
        };
        let added = after
            .packs
            .iter()
            .find(|pack| pack.language == "de-CH")
            .unwrap();
        assert!(!added.coverage.is_empty());
        assert!(
            added
                .coverage
                .iter()
                .all(|group| group.total > 0 && group.accepted == 0 && group.proposed == 0)
        );
        assert_ne!(after.revision, before.revision);
        change.candidate.digest = after.revision;
        change.language = Some(LanguageDecision::LanguageAdd {
            language: "DE-ch".into(),
        });
        assert!(matches!(
            Context::review(engine.as_ref(), &caller, change.clone()).await,
            Err(Error::Conflict)
        ));
        change.language = Some(LanguageDecision::LanguageAdd {
            language: "12345".into(),
        });
        assert!(matches!(
            Context::review(engine.as_ref(), &caller, change).await,
            Err(Error::InvalidRequest)
        ));
    }

    #[tokio::test]
    async fn review_and_apply_bind_to_the_caller_and_publish_the_accepted_wording() {
        let config = crate::fake::FakeSettings::bundled().unwrap();
        let budget = ReadBudget {
            calls: config.jobs,
            bytes: config.cell_bytes,
            items: config.page_items,
        };
        let engine = crate::fake::FakeEngine::new(config).unwrap();
        let caller = Caller {
            person: Some(Name::new("translator").unwrap()),
            role: None,
        };
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../web/src/api/contract.json")).unwrap();
        let query: LookQuery =
            serde_json::from_value(fixture["language_terms_query"].clone()).unwrap();
        let LookReply::LanguageTerms(page) =
            engine.look(&caller, query.clone(), budget).await.unwrap()
        else {
            panic!("language page expected")
        };
        let row = &page.items[0];
        let change = ContextChange {
            resource: ContextResource::Model,
            candidate: Artifact {
                id: Name::new("languages").unwrap(),
                digest: page.revision,
            },
            edit: None,
            register: None,
            relationship: None,
            language: Some(LanguageDecision::LanguageAccept {
                language: "de".into(),
                row: ReviewedLanguageCandidate {
                    id: row.id,
                    digest: row.candidate_digests[0],
                },
            }),
        };
        let ReviewResult::Ready(review) = Context::review(engine.as_ref(), &caller, change.clone())
            .await
            .unwrap()
        else {
            panic!("ready review expected")
        };
        let apply = Apply {
            digest: review.digest,
            approvals: vec![],
        };
        assert!(
            Context::apply(engine.as_ref(), &Caller::anonymous(), apply.clone())
                .await
                .is_err()
        );
        Context::apply(engine.as_ref(), &caller, apply)
            .await
            .unwrap();
        assert!(matches!(
            Context::review(engine.as_ref(), &caller, change).await,
            Err(Error::Conflict)
        ));
        let LookQuery::LanguageTerms(mut accepted) = query else {
            panic!("language query expected")
        };
        accepted.state = LanguageReviewFilter::Accepted;
        let LookReply::LanguageTerms(after) = engine
            .look(&caller, LookQuery::LanguageTerms(accepted), budget)
            .await
            .unwrap()
        else {
            panic!("language page expected")
        };
        assert_ne!(page.revision, after.revision);
        assert_eq!(after.items[0].accepted.as_ref(), row.candidates.first());
        assert_eq!(after.items[0].acceptance.as_ref().unwrap().by, "translator");
    }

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
