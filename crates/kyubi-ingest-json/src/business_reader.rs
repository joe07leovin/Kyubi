//! Shared read-only plugin traversal. No vendor vocabulary, second envelope,
//! checkpoint, retry policy or WAL writer. Trusted composition supplies ports.
use crate::{
    delivery::DeliveryError,
    http_read::{HttpReadLimits, HttpReadTransport},
    mapping::{FieldReport, JsonMapping, MappingLimits},
    outbox::{Outbox, OutboxLimits},
    plugin::{
        Operation,
        read::{PageBinding, PageLimits, PlanLimits},
    },
    plugin_host::{PluginHost, ProcessLimits},
    traversal::{RetainedPage, TraversalLimits, TraversalReport, traverse},
};
use serde_json::{Value, json};
use std::num::NonZeroUsize;

/// All operating bounds captured from an explicit package/deployment policy.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Bounded child invocation.
    pub process: ProcessLimits,
    /// Fixed-origin HTTP budget.
    pub http: HttpReadLimits,
    /// Relative path admission.
    pub plan: PlanLimits,
    /// Decoded page admission.
    pub page: PageLimits,
    /// Projection admission.
    pub mapping: MappingLimits,
    /// Durable retained page admission.
    pub outbox: OutboxLimits,
    /// Whole traversal budget.
    pub traversal: TraversalLimits,
    /// Explicit runtime worker budget for callers of the blocking traversal.
    pub runtime_threads: NonZeroUsize,
}
/// One bounded snapshot traversal, recovering retained bytes before source reads.
/// Run on a blocking worker. The package owns params; the host owns binding,
/// fixed-origin transport, delivery and presentation. A mapping issue cannot
/// discard a valid source record. Report callbacks must not claim activation.
#[allow(clippy::too_many_arguments)]
pub fn collect(
    runtime: &tokio::runtime::Runtime,
    host: &PluginHost,
    transport: &HttpReadTransport,
    binding: &PageBinding,
    params: &Value,
    mapping: &JsonMapping,
    limits: &Limits,
    outbox: &mut Outbox,
    send: impl FnMut(&crate::outbox::PendingSubmission) -> Result<Vec<u8>, DeliveryError>,
    mut report: impl FnMut(&crate::Submission, FieldReport),
    cancelled: impl FnMut() -> bool,
) -> Result<TraversalReport, crate::traversal::TraversalError> {
    use crate::traversal::TraversalError;
    traverse(
        outbox,
        limits.traversal,
        |token| {
            runtime.block_on(async {
                let request = json!({"settings":params,"cursor":token});
                let plan = host
                    .plan_read("plan", &request, limits.plan)
                    .await
                    .map_err(|_| TraversalError::Source)?;
                let response = transport
                    .read(&plan)
                    .await
                    .map_err(|_| TraversalError::Source)?;
                response
                    .ensure_success()
                    .map_err(|_| TraversalError::Source)?;
                let body =
                    std::str::from_utf8(&response.body).map_err(|_| TraversalError::Source)?;
                let request = json!({"settings":params,"body":body});
                let page = host
                    .decode_page("decode", &request, binding, limits.page)
                    .await
                    .map_err(|_| TraversalError::Source)?;
                for entry in &page.submissions {
                    let view = mapping
                        .inspect(&entry.payload)
                        .map_err(|_| TraversalError::Source)?;
                    report(entry, view);
                }
                RetainedPage::from_decoded(page, limits.outbox.bytes)
            })
        },
        send,
        cancelled,
    )
}

/// Obtain ordinary advertised capabilities before collecting. No activation or
/// credential trust is granted by this description.
pub async fn check(host: &PluginHost) -> Result<(), crate::plugin_host::HostError> {
    let descriptor = host.describe("describe").await?;
    if ![Operation::PlanRead, Operation::DecodePage]
        .iter()
        .all(|op| descriptor.capabilities.contains(op))
    {
        return Err(crate::plugin_host::HostError::Configuration);
    }
    Ok(())
}
