//! Shared blocking traversal for native and plugin-decoded HTTP business pages.
//! Caller supplies bounded source acquisition and trusted delivery ports.
use crate::{
    delivery::{DeliveryError, recover_page},
    outbox::Outbox,
};
use std::{collections::HashSet, num::NonZeroUsize};

/// Exact wire bodies supplied by a bounded, validated source decoder.
pub struct RetainedPage {
    /// Whole page, retained atomically before any send.
    pub bodies: Vec<Vec<u8>>,
    /// Opaque source continuation; None denotes completion of this traversal.
    pub next_token: Option<String>,
}
impl RetainedPage {
    /// Stage-ready encoding shared by native and plugin page decoders. No ACK,
    /// send or checkpoint is implied. The host supplies its outbox byte budget.
    pub fn from_decoded(
        page: crate::plugin::read::DecodedPage,
        byte_budget: NonZeroUsize,
    ) -> Result<Self, TraversalError> {
        let mut bodies = Vec::new();
        let mut bytes = 0usize;
        for value in page.submissions {
            let body = value.encode().map_err(|_| TraversalError::Source)?;
            bytes = bytes
                .checked_add(body.len())
                .ok_or(TraversalError::Budget)?;
            if bytes > byte_budget.get() {
                return Err(TraversalError::Budget);
            }
            bodies.push(body);
        }
        Ok(Self {
            bodies,
            next_token: page.next_token,
        })
    }
}
/// Deployment-selected traversal admission. There are no implicit retries.
#[derive(Clone, Copy, serde::Deserialize)]
pub struct TraversalLimits {
    /// Maximum recovered plus freshly acquired pages per invocation.
    pub pages: NonZeroUsize,
}
/// Redacted refusal preserves the accepted cursor and any in-flight page.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TraversalError {
    /// Recovery/send/cancellation failed; never poll beyond it.
    #[error(transparent)]
    Delivery(#[from] DeliveryError),
    /// Source acquisition/decoding failed; host diagnostics remain redacted.
    #[error("business source page could not be acquired or decoded")]
    Source,
    /// Source repeated an opaque cursor.
    #[error("business traversal repeated a cursor; inspect source progress")]
    Progress,
    /// Explicit traversal/page encoding budget exhausted.
    #[error("business traversal exceeded its page or byte budget")]
    Budget,
}
/// Structured result, not a claim of complete source change history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraversalReport {
    /// Fully acknowledged pages in this invocation.
    pub pages: usize,
    /// Items newly acknowledged, including resumed delivery.
    pub acknowledged: usize,
}
/// Complete retained recovery before asking the source for another page.
/// Invoke on a supervised blocking worker; callbacks may drive that worker's
/// runtime. No task/process is spawned and no retry/backoff is invented here.
pub fn traverse(
    outbox: &mut Outbox,
    limits: TraversalLimits,
    mut read: impl FnMut(Option<&str>) -> Result<RetainedPage, TraversalError>,
    mut send: impl FnMut(&crate::outbox::PendingSubmission) -> Result<Vec<u8>, DeliveryError>,
    mut cancelled: impl FnMut() -> bool,
) -> Result<TraversalReport, TraversalError> {
    let mut report = TraversalReport {
        pages: 0,
        acknowledged: 0,
    };
    let recovery = recover_page(outbox, &mut send, &mut cancelled)?;
    if recovery.completed {
        report.pages += 1;
        report.acknowledged += recovery.acknowledged;
        if outbox.checkpoint().map_err(DeliveryError::from)?.is_none() {
            return Ok(report);
        }
    }
    let mut seen = HashSet::new();
    loop {
        if cancelled() {
            return Err(DeliveryError::Cancelled.into());
        }
        if report.pages >= limits.pages.get() {
            return Err(TraversalError::Budget);
        }
        let checkpoint = outbox.checkpoint().map_err(DeliveryError::from)?;
        if !seen.insert(checkpoint.clone()) {
            return Err(TraversalError::Progress);
        }
        let page = read(checkpoint.as_deref())?;
        if cancelled() {
            return Err(DeliveryError::Cancelled.into());
        }
        if page.next_token.is_some()
            && (page.next_token == checkpoint || seen.contains(&page.next_token))
        {
            return Err(TraversalError::Progress);
        }
        outbox
            .stage(
                page.bodies.iter().map(Vec::as_slice),
                checkpoint.as_deref(),
                page.next_token.as_deref(),
            )
            .map_err(DeliveryError::from)?;
        let result = recover_page(outbox, &mut send, &mut cancelled)?;
        report.pages += 1;
        report.acknowledged += result.acknowledged;
        if page.next_token.is_none() {
            return Ok(report);
        }
    }
}
