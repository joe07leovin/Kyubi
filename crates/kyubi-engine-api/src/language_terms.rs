//! Rows and cursors for reviewing one exact language in the model.
use crate::{LanguageTermGroup, LanguageWording};
use serde::{Deserialize, Serialize};
use std::num::{NonZeroU32, NonZeroUsize};

/// Filter and stable continuation for one exact language.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageTermsQuery {
    /// Exact tag; display fallbacks do not change this table.
    pub language: String,
    /// Review state to display.
    pub state: LanguageReviewFilter,
    /// Optional concept type.
    pub group: Option<LanguageTermGroup>,
    /// Case-insensitive search in base wording, labels and synonyms.
    pub search: Option<String>,
    /// Last concept on the preceding page.
    pub after: Option<NonZeroU32>,
    /// Maximum number of rows.
    pub limit: NonZeroUsize,
}

/// Which decisions to show in the review table.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguageReviewFilter {
    /// Include every concept.
    All,
    /// Include only rows awaiting a wording decision.
    ToReview,
    /// Include only rows with accepted wording in this language.
    Accepted,
}

/// How strongly the available sources support a wording.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WordingConfidence {
    /// Identifier-backed or independently corroborated.
    Sure,
    /// Supported by one proposer.
    Likely,
    /// No proposal or conflicting proposals.
    Unknown,
}

/// Signer and time of a site wording decision.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WordingAcceptance {
    /// Actor recorded in the signed change.
    pub by: String,
    /// Recorded time in milliseconds since the Unix epoch.
    pub at_ms: i64,
}

/// Everything the table needs for one concept in the requested language.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageReviewRow {
    /// Stable concept ID, shared by every language.
    pub id: NonZeroU32,
    /// Kind of concept independent of wording confidence.
    pub group: LanguageTermGroup,
    /// Wording from the base dictionary or its legacy alias.
    pub base_label: String,
    /// Proposed wordings with their own evidence.
    pub candidates: Vec<LanguageWording>,
    /// Exact review digests in the same order as the displayed candidates.
    pub candidate_digests: Vec<crate::Digest>,
    /// Confidence across proposals.
    pub confidence: WordingConfidence,
    /// Active wording in the exact requested language, when present.
    pub accepted: Option<LanguageWording>,
    /// Site approval when the active wording was signed locally.
    pub acceptance: Option<WordingAcceptance>,
}

/// One bounded page in permanent-ID order.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageTermsPage {
    /// Revision used as the candidate digest for a signed wording change.
    pub revision: crate::Digest,
    /// Rows matching the request.
    pub items: Vec<LanguageReviewRow>,
    /// Exclusive cursor for the next page with the same filters.
    pub next: Option<NonZeroU32>,
}

impl crate::LanguageTermView {
    /// Content revision for an ordered snapshot of exact-language wordings.
    pub fn revision(rows: &[Self]) -> Result<crate::Digest, crate::Error> {
        use sha2::{Digest as _, Sha256};
        let bytes = serde_json::to_vec(rows).map_err(|_| crate::Error::Unavailable)?;
        Ok(crate::Digest(kyubi_core::Hash32::from_bytes(
            Sha256::digest(bytes).into(),
        )))
    }
}

impl LanguageReviewRow {
    /// Resolve a decision against the proposals currently visible for this exact tag.
    pub fn reviewed_wording(
        &self,
        language: &str,
        reviewed: &ReviewedLanguageCandidate,
    ) -> Result<&LanguageWording, crate::Error> {
        if self.id == reviewed.id {
            for candidate in &self.candidates {
                if candidate.review_candidate(language, self.id)? == *reviewed {
                    return Ok(candidate);
                }
            }
        }
        Err(crate::Error::Conflict)
    }

    /// Review state of the shipped wording before any signed site override.
    pub fn from_pack(
        id: NonZeroU32,
        group: LanguageTermGroup,
        base_label: String,
        wording: Option<LanguageWording>,
    ) -> Self {
        let (accepted, candidates, confidence) = match wording {
            Some(w) if w.base => (Some(w), Vec::new(), WordingConfidence::Sure),
            Some(w) => {
                let confidence = if w.provenance.iter().any(|p| !p.source_id.is_empty()) {
                    WordingConfidence::Sure
                } else {
                    WordingConfidence::Likely
                };
                (None, vec![w], confidence)
            }
            None => (None, Vec::new(), WordingConfidence::Unknown),
        };
        Self {
            id,
            group,
            base_label,
            candidates,
            candidate_digests: Vec::new(),
            confidence,
            accepted,
            acceptance: None,
        }
    }
}

impl LanguageTermsPage {
    /// Apply the same filter and continuation behavior in both doors.
    pub fn filtered(
        query: &LanguageTermsQuery,
        revision: crate::Digest,
        rows: impl Iterator<Item = LanguageReviewRow>,
    ) -> Result<Self, crate::Error> {
        let search = query.search.as_deref().unwrap_or("").trim().to_lowercase();
        let matching = rows.filter(|r| {
            query.after.is_none_or(|after| r.id > after)
                && query.group.is_none_or(|g| g == r.group)
                && match query.state {
                    LanguageReviewFilter::All => true,
                    LanguageReviewFilter::Accepted => r.accepted.is_some(),
                    LanguageReviewFilter::ToReview => r.accepted.is_none(),
                }
                && (search.is_empty()
                    || r.base_label.to_lowercase().contains(&search)
                    || r.accepted.iter().chain(&r.candidates).any(|w| {
                        std::iter::once(&w.label)
                            .chain(&w.synonyms)
                            .any(|text| text.to_lowercase().contains(&search))
                    }))
        });
        let mut page = Self::collect(matching, query.limit, revision);
        for row in &mut page.items {
            row.candidate_digests = row
                .candidates
                .iter()
                .map(|w| {
                    w.review_candidate(&query.language, row.id)
                        .map(|r| r.digest)
                })
                .collect::<Result<_, _>>()?;
        }
        Ok(page)
    }

    /// Collect at most one page from a filtered, ID-ordered iterator, probing one extra match.
    fn collect(
        rows: impl Iterator<Item = LanguageReviewRow>,
        limit: NonZeroUsize,
        revision: crate::Digest,
    ) -> Self {
        let mut rows = rows;
        let items: Vec<_> = rows.by_ref().take(limit.get()).collect();
        let next = if rows.next().is_some() {
            items.last().map(|row| row.id)
        } else {
            None
        };
        Self {
            items,
            next,
            revision,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::cell::Cell;

    #[test]
    fn first_page_of_large_model_materializes_only_one_extra_matching_row() {
        let visited = Cell::new(0);
        let rows = (1..=100_000u32).filter_map(NonZeroU32::new).map(|id| {
            visited.set(visited.get() + 1);
            LanguageReviewRow::from_pack(id, LanguageTermGroup::Unit, id.to_string(), None)
        });
        let query = LanguageTermsQuery {
            language: "de".into(),
            state: LanguageReviewFilter::ToReview,
            group: Some(LanguageTermGroup::Unit),
            search: None,
            after: None,
            limit: NonZeroUsize::MIN,
        };
        let page = LanguageTermsPage::filtered(
            &query,
            crate::Digest(kyubi_core::Hash32::from_bytes([0; 32])),
            rows,
        )
        .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.next, Some(NonZeroU32::MIN));
        assert_eq!(visited.get(), 2);
    }
}

/// Language tags installed for the selected dictionary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguagePacksView {
    /// Configured source order for display labels, independent of exact-language coverage.
    pub fallback: LabelFallback,
    /// Base tag from the selected dictionary, absent for a legacy dictionary without one.
    pub base_language: Option<String>,
    /// Selected dictionary and registered-language catalog revision.
    pub revision: crate::Digest,
    /// Sorted by exact tag.
    pub packs: Vec<LanguagePackSummary>,
}

/// Sources considered by display-label lookup, in configured priority order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelSource {
    /// Exact output tag.
    Output,
    /// Configured site language.
    Site,
    /// Selected dictionary's declared base language.
    Dictionary,
    /// Permanent alias.
    Alias,
}

/// Site display policy shown when registering a language.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelFallback {
    /// Order of candidate label sources.
    pub order: Vec<LabelSource>,
    /// Exact site tag, if the site has selected one.
    pub site_language: Option<String>,
}
impl LabelFallback {
    /// The shipped policy used when the site has not overridden it.
    pub fn shipped() -> Result<Self, crate::Error> {
        serde_json::from_str(include_str!("../../../config/label-fallback.json"))
            .map_err(|_| crate::Error::Unavailable)
    }
}

/// Coverage in a language before applying display fallbacks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguagePackSummary {
    /// Exact tag.
    pub language: String,
    /// Concept counts for each registered type.
    pub coverage: Vec<LanguageGroupCoverage>,
    /// Outputs explicitly configured to render this language.
    pub outputs: Vec<String>,
}

/// Coverage of one concept type; a synonym does not add another concept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageGroupCoverage {
    /// Registered namespace.
    pub group: LanguageTermGroup,
    /// Registered concepts, including untranslated ones.
    pub total: usize,
    /// Concepts with active wording in this exact language.
    pub accepted: usize,
    /// Concepts with a proposed wording awaiting review.
    pub proposed: usize,
}

/// Wording changes submitted to the existing context review/apply capability.
/// The enclosing candidate digest binds the selected dictionary revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum LanguageDecision {
    /// Register an empty exact-language table for the selected dictionary.
    LanguageAdd {
        /// Exact tag chosen by the reviewer.
        language: String,
    },
    /// Accept one exact candidate from the review table.
    LanguageAccept {
        /// Exact language tag.
        language: String,
        /// Reviewed concept and candidate evidence.
        row: ReviewedLanguageCandidate,
    },
    /// Refuse one candidate without removing any previously accepted wording.
    LanguageRefuse {
        /// Exact language tag.
        language: String,
        /// Reviewed concept and candidate evidence.
        row: ReviewedLanguageCandidate,
    },
    /// Accept the exact candidates presented together for review.
    LanguageAcceptGroup {
        /// Exact language tag.
        language: String,
        /// Each reviewed row, ordered by permanent ID.
        rows: Vec<ReviewedLanguageCandidate>,
    },
    /// Supply a person's own wording for one concept.
    LanguageSetWording {
        /// Exact language tag.
        language: String,
        /// Permanent concept ID.
        id: NonZeroU32,
        /// Wording to review and sign.
        label: String,
        /// Reverse wording for a link kind.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        back: Option<String>,
        /// Additional forms included in the same signed change.
        synonyms: Vec<String>,
    },
}

impl LanguageWording {
    /// Stable review token covering the exact tag, ID, text, synonyms and all evidence.
    pub fn review_candidate(
        &self,
        language: &str,
        id: NonZeroU32,
    ) -> Result<ReviewedLanguageCandidate, crate::Error> {
        use sha2::{Digest as _, Sha256};
        let payload = serde_json::to_vec(&("language-candidate-v1", language, id, self))
            .map_err(|_| crate::Error::InvalidRequest)?;
        let digest = kyubi_core::Hash32::from_bytes(Sha256::digest(payload).into());
        Ok(ReviewedLanguageCandidate {
            id,
            digest: crate::Digest(digest),
        })
    }
}

/// Identifies the exact proposed wording and evidence that a person reviewed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewedLanguageCandidate {
    /// Permanent concept number.
    pub id: NonZeroU32,
    /// Digest of the proposed wording and its evidence as reviewed.
    pub digest: crate::Digest,
}

/// A site catalog registration or an edit to an existing language table.
#[derive(Clone, Debug)]
pub enum SiteLanguageChange {
    /// A new exact tag with its signer and application time.
    Register {
        /// Exact tag.
        language: String,
        /// Who accepted the change and when.
        signed: WordingAcceptance,
    },
    /// A signed decision about one or more words.
    Wording(SiteWordingDecision),
}

impl LanguageDecision {
    /// BCP 47 considers casing equivalent on registration. Wording edits address a stored spelling exactly.
    pub fn matches_registered_tag(&self, tag: &str) -> bool {
        if matches!(self, Self::LanguageAdd { .. }) {
            self.language().eq_ignore_ascii_case(tag)
        } else {
            self.language() == tag
        }
    }

    /// Resolve the catalog preconditions and capture the reviewed change before applying it.
    pub fn resolve_site(
        &self,
        installed: bool,
        budget: crate::ReadBudget,
        signed: WordingAcceptance,
        lookup: impl FnMut(NonZeroU32) -> Option<LanguageReviewRow>,
    ) -> Result<SiteLanguageChange, crate::Error> {
        if let Self::LanguageAdd { language } = self {
            self.validate(budget)?;
            oxilangtag::LanguageTag::parse(language.as_str())
                .map_err(|_| crate::Error::InvalidRequest)?;
            if installed {
                return Err(crate::Error::Conflict);
            }
            return Ok(SiteLanguageChange::Register {
                language: language.clone(),
                signed,
            });
        }
        if !installed {
            return Err(crate::Error::NotFound);
        }
        Ok(SiteLanguageChange::Wording(SiteWordingDecision {
            language: self.language().into(),
            rows: self.resolve(budget, lookup)?,
            signed,
            refused: matches!(self, Self::LanguageRefuse { .. }),
        }))
    }

    /// Resolve the entire selection against one dictionary revision before recording any change.
    /// The caller supplies the exact-language row lookup for that revision.
    pub fn resolve(
        &self,
        budget: crate::ReadBudget,
        mut lookup: impl FnMut(NonZeroU32) -> Option<LanguageReviewRow>,
    ) -> Result<Vec<ResolvedWording>, crate::Error> {
        self.validate(budget)?;
        let mut reviewed = |row: &ReviewedLanguageCandidate| {
            let current = lookup(row.id).ok_or(crate::Error::Conflict)?;
            let wording = current.reviewed_wording(self.language(), row)?.clone();
            Ok(ResolvedWording {
                id: row.id,
                wording,
            })
        };
        match self {
            Self::LanguageAdd { .. } => Err(crate::Error::InvalidRequest),
            Self::LanguageAccept { row, .. } | Self::LanguageRefuse { row, .. } => {
                Ok(vec![reviewed(row)?])
            }
            Self::LanguageAcceptGroup { rows, .. } => rows.iter().map(reviewed).collect(),
            Self::LanguageSetWording {
                id,
                label,
                back,
                synonyms,
                ..
            } => {
                let row = lookup(*id)
                    .filter(|r| r.id == *id)
                    .ok_or(crate::Error::Conflict)?;
                if (row.group == LanguageTermGroup::LinkKind) != back.is_some() {
                    return Err(crate::Error::InvalidRequest);
                }
                Ok(vec![ResolvedWording {
                    id: *id,
                    wording: LanguageWording {
                        group: row.group,
                        back: back.clone(),
                        base: false,
                        label: label.clone(),
                        synonyms: synonyms.clone(),
                        provenance: Vec::new(),
                    },
                }])
            }
        }
    }

    /// Exact dictionary tag whose wording will change.
    pub fn language(&self) -> &str {
        match self {
            Self::LanguageAdd { language }
            | Self::LanguageAccept { language, .. }
            | Self::LanguageRefuse { language, .. }
            | Self::LanguageAcceptGroup { language, .. }
            | Self::LanguageSetWording { language, .. } => language,
        }
    }

    /// Check the bounded request before looking up or storing any reviewed row.
    pub fn validate(&self, budget: crate::ReadBudget) -> Result<(), crate::Error> {
        let tag = self.language();
        if tag.len() > budget.bytes.get() {
            return Err(crate::Error::Budget);
        }
        if !tag
            .split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err(crate::Error::InvalidRequest);
        }
        match self {
            Self::LanguageAdd { .. }
            | Self::LanguageAccept { .. }
            | Self::LanguageRefuse { .. } => Ok(()),
            Self::LanguageAcceptGroup { rows, .. } => {
                if rows.len() > budget.items.get() {
                    return Err(crate::Error::Budget);
                }
                if rows.is_empty() || !rows.windows(2).all(|pair| pair[0].id < pair[1].id) {
                    return Err(crate::Error::InvalidRequest);
                }
                Ok(())
            }
            Self::LanguageSetWording {
                label,
                synonyms,
                back,
                ..
            } => {
                if synonyms.len() >= budget.items.get() {
                    return Err(crate::Error::Budget);
                }
                let mut remaining = budget.bytes.get() - tag.len();
                if let Some(reverse) = back {
                    remaining = remaining
                        .checked_sub(reverse.len())
                        .ok_or(crate::Error::Budget)?;
                    if reverse.is_empty()
                        || reverse.trim() != reverse
                        || reverse.chars().any(char::is_control)
                    {
                        return Err(crate::Error::InvalidRequest);
                    }
                }
                let mut distinct = std::collections::BTreeSet::new();
                for form in std::iter::once(label).chain(synonyms) {
                    remaining = remaining
                        .checked_sub(form.len())
                        .ok_or(crate::Error::Budget)?;
                    if form.is_empty()
                        || form.trim() != form
                        || form.chars().any(char::is_control)
                        || !distinct.insert(form)
                    {
                        return Err(crate::Error::InvalidRequest);
                    }
                }
                Ok(())
            }
        }
    }
}

/// Exact wording and evidence preserved when a site decision is recorded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedWording {
    /// Permanent concept ID.
    pub id: NonZeroU32,
    /// Wording presented to the signer or entered by them.
    pub wording: LanguageWording,
}

/// A recorded wording decision, including the evidence that was present at review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteWordingDecision {
    /// Exact language selected at review.
    pub language: String,
    /// The person identified by the signed change and its application time.
    pub signed: WordingAcceptance,
    /// A refusal suppresses only the exact reviewed wording and evidence.
    pub refused: bool,
    /// Resolved concepts from the same atomic change, sorted by permanent ID.
    pub rows: Vec<ResolvedWording>,
}

impl SiteWordingDecision {
    /// Project a recorded decision onto the current dictionary, before filtering and paging.
    pub fn project(&self, language: &str, row: &mut LanguageReviewRow) {
        if self.language != language {
            return;
        }
        let Ok(index) = self.rows.binary_search_by_key(&row.id, |r| r.id) else {
            return;
        };
        let wording = &self.rows[index].wording;
        row.candidates.retain(|candidate| candidate != wording);
        row.candidate_digests.clear();
        if !self.refused {
            row.accepted = Some(wording.clone());
            row.acceptance = Some(self.signed.clone());
        }
        row.confidence = if row.accepted.is_some() {
            WordingConfidence::Sure
        } else {
            match row.candidates.as_slice() {
                [one] if one.provenance.iter().any(|p| !p.source_id.is_empty()) => {
                    WordingConfidence::Sure
                }
                [_] => WordingConfidence::Likely,
                _ => WordingConfidence::Unknown,
            }
        };
    }
}

#[cfg(test)]
mod decision_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{Digest, Error, ReadBudget};
    use kyubi_core::Hash32;

    #[test]
    fn typed_link_preserves_both_directions_and_other_groups_refuse_a_reverse() {
        let id = NonZeroU32::MIN;
        let decision = LanguageDecision::LanguageSetWording {
            id,
            language: "en".into(),
            label: "feeds".into(),
            synonyms: vec![],
            back: Some("fed by".into()),
        };
        let budget = ReadBudget {
            items: NonZeroUsize::MIN,
            bytes: NonZeroUsize::new(80).unwrap(),
            calls: NonZeroUsize::MIN,
        };
        let resolve = |group| {
            decision.resolve(budget, |id| {
                Some(LanguageReviewRow::from_pack(
                    id,
                    group,
                    "feeds".into(),
                    None,
                ))
            })
        };
        let links = resolve(LanguageTermGroup::LinkKind).unwrap();
        assert_eq!(links[0].wording.back.as_deref(), Some("fed by"));
        assert!(matches!(
            resolve(LanguageTermGroup::Unit),
            Err(Error::InvalidRequest)
        ));
    }

    #[test]
    fn reviewed_candidate_binds_the_wording_evidence_tag_and_concept() {
        let mut wording = LanguageWording {
            group: LanguageTermGroup::EquipmentClass,
            label: "Behälter".into(),
            synonyms: vec![],
            back: None,
            base: false,
            provenance: vec![crate::LanguageEvidence {
                source: "Site glossary".into(),
                source_id: "T1".into(),
                version: None,
                licence: "site".into(),
            }],
        };
        let id = NonZeroU32::MIN;
        let token = |w: &LanguageWording, tag, id| w.review_candidate(tag, id).unwrap().digest;
        let original = token(&wording, "de", id);
        assert_eq!(original, token(&wording.clone(), "de", id));
        assert_ne!(original, token(&wording, "de-CH", id));
        assert_ne!(original, token(&wording, "de", id.saturating_add(1)));
        wording.provenance[0].version = Some("2".into());
        let revised = token(&wording, "de", id);
        assert_ne!(original, revised);
        wording.synonyms.push("Tank".into());
        let with_synonym = token(&wording, "de", id);
        assert_ne!(revised, with_synonym);
        wording.label = "Speicher".into();
        assert_ne!(with_synonym, token(&wording, "de", id));
        let reviewed = wording.review_candidate("de", id).unwrap();
        let mut row =
            LanguageReviewRow::from_pack(id, wording.group, "Tank".into(), Some(wording.clone()));
        assert_eq!(row.reviewed_wording("de", &reviewed).unwrap(), &wording);
        assert!(matches!(
            row.reviewed_wording("de-CH", &reviewed),
            Err(Error::Conflict)
        ));
        row.candidates[0].provenance.clear();
        assert!(matches!(
            row.reviewed_wording("de", &reviewed),
            Err(Error::Conflict)
        ));
        row.candidates.clear();
        assert!(matches!(
            row.reviewed_wording("de", &reviewed),
            Err(Error::Conflict)
        ));
    }

    #[test]
    fn group_review_requires_a_bounded_nonempty_ordered_selection() {
        let budget = ReadBudget {
            items: NonZeroUsize::MIN.saturating_add(1),
            bytes: NonZeroUsize::MIN.saturating_add(255),
            calls: NonZeroUsize::MIN,
        };
        let row = |id| ReviewedLanguageCandidate {
            id,
            digest: Digest(Hash32::from_bytes([1; 32])),
        };
        let one = NonZeroU32::MIN;
        let two = one.saturating_add(1);
        let validate = |rows| {
            LanguageDecision::LanguageAcceptGroup {
                language: "de-CH".into(),
                rows,
            }
            .validate(budget)
        };
        assert!(validate(vec![row(one), row(two)]).is_ok());
        assert!(matches!(validate(vec![]), Err(Error::InvalidRequest)));
        assert!(matches!(
            validate(vec![row(one), row(one)]),
            Err(Error::InvalidRequest)
        ));
        assert!(matches!(
            validate(vec![row(two), row(one)]),
            Err(Error::InvalidRequest)
        ));
        assert!(matches!(
            validate(vec![row(one), row(two), row(two)]),
            Err(Error::Budget)
        ));
    }

    #[test]
    fn refusal_preserves_signed_wording_and_a_revised_proposal() {
        let id = NonZeroU32::MIN;
        let proposal = LanguageWording {
            group: LanguageTermGroup::Unit,
            back: None,
            base: false,
            label: "Stunde".into(),
            synonyms: vec![],
            provenance: vec![],
        };
        let mut row =
            LanguageReviewRow::from_pack(id, proposal.group, "hour".into(), Some(proposal.clone()));
        let mut revised = proposal.clone();
        revised.synonyms.push("h".into());
        let signed = WordingAcceptance {
            by: "translator".into(),
            at_ms: 42,
        };
        let mut decision = SiteWordingDecision {
            language: "de".into(),
            signed: signed.clone(),
            refused: false,
            rows: vec![ResolvedWording {
                id,
                wording: revised.clone(),
            }],
        };
        decision.project("de", &mut row);
        row.candidates.push(revised.clone());
        decision.rows[0].wording = proposal;
        decision.refused = true;
        decision.project("de-CH", &mut row);
        assert_eq!(row.candidates.len(), 2);
        decision.project("de", &mut row);
        assert_eq!(row.candidates, [revised.clone()]);
        assert_eq!(row.accepted, Some(revised));
        assert_eq!(row.acceptance, Some(signed));
    }

    #[test]
    fn group_resolution_requires_every_reviewed_row_to_still_match() {
        let budget = ReadBudget {
            items: NonZeroUsize::MIN.saturating_add(1),
            bytes: NonZeroUsize::MIN.saturating_add(255),
            calls: NonZeroUsize::MIN,
        };
        let wording = LanguageWording {
            group: LanguageTermGroup::Unit,
            back: None,
            base: false,
            label: "Stunde".into(),
            synonyms: vec![],
            provenance: vec![],
        };
        let one = NonZeroU32::MIN;
        let two = one.saturating_add(1);
        let decision = LanguageDecision::LanguageAcceptGroup {
            language: "de".into(),
            rows: [one, two]
                .into_iter()
                .map(|id| wording.review_candidate("de", id).unwrap())
                .collect(),
        };
        let lookup = |id| {
            LanguageReviewRow::from_pack(id, wording.group, "hour".into(), Some(wording.clone()))
        };
        let resolved = decision.resolve(budget, |id| Some(lookup(id))).unwrap();
        assert_eq!(
            resolved.iter().map(|r| r.id).collect::<Vec<_>>(),
            [one, two]
        );
        assert!(matches!(
            decision.resolve(budget, |id| (id == one).then(|| lookup(id))),
            Err(Error::Conflict)
        ));
    }
}
