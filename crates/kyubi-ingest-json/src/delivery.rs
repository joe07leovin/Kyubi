//! Host-owned durable ingress and blocking page recovery. No source polling,
//! plugin credentials, arbitrary HTTP mutations or independent WAL writer.
use crate::ingress_protocol::{self, ACCEPTED_DUPLICATE, ACCEPTED_NEW, REVISION_CONFLICT};
use crate::{
    http_read::{HttpReadConfig, HttpReadLimits, HttpReadTransport, TrustRoots},
    outbox::{Outbox, OutboxError, PendingSubmission},
    plugin::read::ReadPlan,
    receipt::AcceptedReceipt,
};
use kyubi_core::business::{DeliveryKey, IdentityPart};
use std::{net::SocketAddr, num::NonZeroUsize};
use tokio_util::sync::CancellationToken;

/// Redacted delivery errors preserve retained data and never trigger retries.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DeliveryError {
    /// Invalid host-owned endpoint/secret reference resolution or exact request.
    #[error("invalid business delivery configuration or retained request")]
    Configuration,
    /// Cancelled before the next local/send action began.
    #[error("business delivery cancelled; retained page is unchanged or partially acknowledged")]
    Cancelled,
    /// A send may have sealed; reconcile via unchanged identity/content.
    #[error("business delivery outcome is uncertain; retained bytes require reconciliation")]
    Uncertain,
    /// Known ingress refusal, including authentication/capacity; no automatic retry.
    #[error("business ingress refused submission (HTTP {0}); page retained")]
    Refused(u16),
    /// Existing source revision has different content; no automatic retry.
    #[error("business ingress reported a revision conflict; reconciliation required")]
    Conflict,
    /// Local recovery/commit failure remains explicit.
    #[error(transparent)]
    Storage(#[from] OutboxError),
}
/// Dedicated authenticated numeric-loopback ingress sender. No Debug/secrets.
/// This is observation delivery, not permission to issue PLC/business commands.
pub struct IngressSender {
    transport: HttpReadTransport,
    plan: ReadPlan,
    receipt_bytes: NonZeroUsize,
}
impl IngressSender {
    /// Credential value must be resolved by trusted host composition, not a plugin.
    /// Existing ingress is local HTTP only; remote/TLS ingress is a separate capability.
    pub fn new(
        address: SocketAddr,
        token: String,
        limits: HttpReadLimits,
    ) -> Result<Self, DeliveryError> {
        if !address.ip().is_loopback() || !ingress_protocol::valid_token(&token) {
            return Err(DeliveryError::Configuration);
        }
        let transport = HttpReadTransport::new(
            HttpReadConfig {
                base_url: format!("http://{address}/"),
                headers: vec![
                    ("Authorization".into(), format!("Bearer {token}")),
                    ("Content-Type".into(), "application/json".into()),
                ],
                allow_loopback_http: true,
                trust: TrustRoots::System,
            },
            limits,
        )
        .map_err(|_| DeliveryError::Configuration)?;
        let path = ingress_protocol::OBSERVATIONS_PATH
            .trim_start_matches('/')
            .split('/')
            .map(|s| IdentityPart::new(s).map_err(|_| DeliveryError::Configuration))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            transport,
            plan: ReadPlan {
                path,
                query: Vec::new(),
            },
            receipt_bytes: limits.response_bytes,
        })
    }
    /// One attempt only. Dropped/timed-out/cancelled in-flight replies are uncertain.
    pub async fn send(
        &self,
        pending: &PendingSubmission,
        stop: &CancellationToken,
    ) -> Result<Vec<u8>, DeliveryError> {
        if stop.is_cancelled() {
            return Err(DeliveryError::Cancelled);
        }
        let value = crate::decode(&pending.body).map_err(|_| DeliveryError::Configuration)?;
        if pending.key
            != (DeliveryKey {
                identity: value.identity.digest(),
                content: value.content_digest,
            })
        {
            return Err(DeliveryError::Configuration);
        }
        let response = tokio::select! { biased;
            ()=stop.cancelled()=>return Err(DeliveryError::Uncertain),
            result=self.transport.post_submission(&self.plan,&pending.body)=>result.map_err(|_|DeliveryError::Uncertain)?,
        };
        match response.status {
            ACCEPTED_DUPLICATE | ACCEPTED_NEW => {}
            REVISION_CONFLICT => return Err(DeliveryError::Conflict),
            status => return Err(DeliveryError::Refused(status)),
        }
        AcceptedReceipt::decode(&response.body, pending.key, self.receipt_bytes)
            .map_err(|_| DeliveryError::Uncertain)?;
        Ok(response.body)
    }
}
/// Structured outcome suitable for a host report; no payload or secret values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryReport {
    /// Items newly marked accepted in this attempt.
    pub acknowledged: usize,
    /// A retained page was completed; false means there was no page to recover.
    pub completed: bool,
}
/// Recover before polling. Run on a supervised blocking host worker. The trusted
/// sender callback may drive native async I/O with that worker's runtime; neither
/// this function nor Outbox spawns detached tasks or invents retry policy.
/// On any error retain state, reopen/inspect as needed, and do not poll a new page.
pub fn recover_page(
    outbox: &mut Outbox,
    mut send: impl FnMut(&PendingSubmission) -> Result<Vec<u8>, DeliveryError>,
    mut cancelled: impl FnMut() -> bool,
) -> Result<RecoveryReport, DeliveryError> {
    let mut report = RecoveryReport {
        acknowledged: 0,
        completed: false,
    };
    if cancelled() {
        return Err(DeliveryError::Cancelled);
    }
    if !outbox.has_page()? {
        return Ok(report);
    }
    while let Some(pending) = outbox.next_pending()? {
        if cancelled() {
            return Err(DeliveryError::Cancelled);
        }
        let receipt = send(&pending)?;
        if cancelled() {
            return Err(DeliveryError::Uncertain);
        }
        outbox.acknowledge(pending.key, &receipt)?;
        report.acknowledged += 1;
    }
    if cancelled() {
        return Err(DeliveryError::Cancelled);
    }
    outbox.finish()?;
    report.completed = true;
    Ok(report)
}
