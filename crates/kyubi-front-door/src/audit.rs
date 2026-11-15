//! No queue or retry here: audit is handed immediately to its engine owner.
use kyubi_engine_api::*;
pub(crate) fn submit(
    sink: &dyn AuditSink,
    caller: &Caller,
    group: Option<Group>,
    phase: Phase,
    decision: AuditDecision,
) -> Result<(), Error> {
    sink.record(Audit {
        caller: caller.clone(),
        group,
        phase,
        decision,
    })
    .map_err(|_| Error::AuditUnavailable)
}
