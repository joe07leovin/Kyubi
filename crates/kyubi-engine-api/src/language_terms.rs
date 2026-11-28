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
    /// Rows matching the request.
    pub items: Vec<LanguageReviewRow>,
    /// Exclusive cursor for the next page with the same filters.
    pub next: Option<NonZeroU32>,
}

impl LanguageReviewRow {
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
        rows: impl Iterator<Item = LanguageReviewRow>,
    ) -> Self {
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
        Self::collect(matching, query.limit)
    }

    /// Collect at most one page from a filtered, ID-ordered iterator, probing one extra match.
    pub fn collect(rows: impl Iterator<Item = LanguageReviewRow>, limit: NonZeroUsize) -> Self {
        let mut rows = rows;
        let items: Vec<_> = rows.by_ref().take(limit.get()).collect();
        let next = if rows.next().is_some() {
            items.last().map(|row| row.id)
        } else {
            None
        };
        Self { items, next }
    }
}

#[cfg(test)]
mod tests {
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
        let page = LanguageTermsPage::filtered(&query, rows);
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.next, Some(NonZeroU32::MIN));
        assert_eq!(visited.get(), 2);
    }
}

/// Language tags installed for the selected dictionary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguagePacksView {
    /// Sorted by exact tag.
    pub packs: Vec<LanguagePackSummary>,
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
