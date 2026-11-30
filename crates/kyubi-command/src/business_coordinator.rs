//! Durable business request/review application, with no vendor transport.
mod execution;
use crate::journal::{Journal, Projection, next_head};
use crate::{CoordinatorError, LedgerLimits, Receipt};
use kyubi_business::business_action::{
    BusinessActionPolicy, BusinessActionRequest, BusinessActionReview,
};
use kyubi_business::business_action_audit::BusinessActionAudit;
use kyubi_business::business_execution::{BusinessEvidence, BusinessExecutionRecord};
use kyubi_command_contract::command::CommandId;
use kyubi_command_contract::command_execution::CommandState;
use kyubi_core::TimestampMs;
use kyubi_core::{
    ActorId, ChainHead, Envelope, LogId, LogKind, LogStore, Record, RecordRef, SeqId,
};
use std::collections::HashMap;

struct Entry {
    request: BusinessActionRequest,
    root: RecordRef,
    latest: RecordRef,
    state: CommandState,
    observation: Option<RecordRef>,
    baseline: Option<BusinessEvidence>,
    started_at: Option<TimestampMs>,
}
impl Entry {
    fn receipt(&self, duplicate: bool) -> Receipt {
        Receipt {
            request: self.root.clone(),
            latest: self.latest.clone(),
            state: self.state,
            duplicate,
        }
    }
}
struct Ledger {
    log: LogId,
    head: Option<ChainHead>,
    entries: HashMap<CommandId, Entry>,
    roots: HashMap<SeqId, CommandId>,
    limits: LedgerLimits,
    active: HashMap<kyubi_business::business_action::BusinessTarget, CommandId>,
    parameter_bytes: usize,
    parameter_budget: usize,
}
impl Ledger {
    fn admission(
        &self,
        request: &BusinessActionRequest,
    ) -> Result<Option<&Entry>, CoordinatorError> {
        if let Some(entry) = self.entries.get(request.id()) {
            if !entry.request.same_intent(request) {
                return Err(CoordinatorError::Conflict);
            }
            return Ok(Some(entry));
        }
        if self.entries.len() >= self.limits.max_commands() {
            return Err(CoordinatorError::Capacity);
        }
        if self
            .parameter_bytes
            .checked_add(request.parameters().len())
            .is_none_or(|bytes| bytes > self.parameter_budget)
        {
            return Err(CoordinatorError::ParameterCapacity);
        }
        Ok(None)
    }
}
impl Projection for Ledger {
    fn head(&self) -> Option<ChainHead> {
        self.head
    }
    fn apply(&mut self, envelope: &Envelope) -> Result<(), CoordinatorError> {
        let head = next_head(&self.log, self.head, envelope)?;
        let unreadable = || CoordinatorError::InvalidHistory("unreadable business record");
        if let Some(event) = envelope.open::<BusinessExecutionRecord>() {
            self.execution(envelope, &event.map_err(|_| unreadable())?)?;
            self.head = Some(head);
            return Ok(());
        }
        let Some(audit) = envelope.open::<BusinessActionAudit>() else {
            return Err(CoordinatorError::InvalidHistory(
                "non-business record in business journal",
            ));
        };
        let audit = audit.map_err(|_| unreadable())?;
        let at = RecordRef {
            log: self.log.clone(),
            seq: envelope.id(),
        };
        if let Some(request) = audit.request() {
            if self.admission(request)?.is_some() {
                return Err(CoordinatorError::InvalidHistory(
                    "duplicate business request in journal",
                ));
            }
            self.roots.insert(envelope.id(), request.id().clone());
            self.parameter_bytes += request.parameters().len();
            self.entries.insert(
                request.id().clone(),
                Entry {
                    request: request.clone(),
                    root: at.clone(),
                    latest: at,
                    state: CommandState::Pending,
                    observation: None,
                    baseline: None,
                    started_at: None,
                },
            );
        } else {
            let reference = audit.request_ref().ok_or(CoordinatorError::InvalidHistory(
                "missing business request reference",
            ))?;
            if reference.log != self.log {
                return Err(CoordinatorError::InvalidHistory(
                    "foreign business request reference",
                ));
            }
            let id = self
                .roots
                .get(&reference.seq)
                .ok_or(CoordinatorError::InvalidHistory(
                    "business review has no request",
                ))?;
            let entry = self
                .entries
                .get_mut(id)
                .ok_or(CoordinatorError::UnknownRequest)?;
            if entry.state != CommandState::Pending || reference != &entry.root {
                return Err(CoordinatorError::InvalidHistory(
                    "invalid business review transition",
                ));
            }
            if audit.is_approved() {
                let context = entry.request.context();
                if audit.actor() == &context.by
                    || audit.policy_digest() != Some(context.policy)
                    || audit.at() < context.received_at
                    || audit.at() < context.issued_at
                    || audit.at() >= context.expires_at
                    || audit
                        .observation_ref()
                        .is_none_or(|r| r.log.kind != LogKind::Raw || r.log.edge != self.log.edge)
                {
                    return Err(CoordinatorError::InvalidHistory(
                        "business approval contradicts request",
                    ));
                }
                entry.state = CommandState::Approved;
            } else {
                entry.state = CommandState::Refused(
                    audit
                        .refusal()
                        .ok_or(CoordinatorError::InvalidHistory("missing business refusal"))?,
                );
            }
            entry.latest = at;
            entry.observation = audit.observation_ref().cloned();
        }
        self.head = Some(head);
        Ok(())
    }
}

/// Owns a bounded, separately provisioned business write journal.
///
/// Sync-before-receipt, replay and interrupted-append handling use the same
/// journal as scalar commands. No driver is owned and approval never dispatches.
pub struct BusinessCoordinator<L: LogStore> {
    journal: Journal<L, Ledger>,
}
impl<L: LogStore> BusinessCoordinator<L> {
    /// Reconstructs retained identities and validates all request/review history.
    /// Never open an existing scalar command journal as a business journal.
    /// Aggregate retained parameters default to the shared business payload bound.
    /// Use an explicit budget when the deployment needs more retained data.
    pub async fn open(store: L, limits: LedgerLimits) -> Result<Self, CoordinatorError> {
        Self::open_bounded(
            store,
            limits,
            kyubi_adapter_contract::submission::MAX_PAYLOAD_BYTES,
        )
        .await
    }
    /// Opens with deployment-configured identity and aggregate parameter bounds.
    /// Replays exceeding either bound fail closed without evicting old identities.
    pub async fn open_with_parameter_budget(
        store: L,
        limits: LedgerLimits,
        parameter_budget: std::num::NonZeroUsize,
    ) -> Result<Self, CoordinatorError> {
        Self::open_bounded(store, limits, parameter_budget.get()).await
    }
    async fn open_bounded(
        store: L,
        limits: LedgerLimits,
        parameter_budget: usize,
    ) -> Result<Self, CoordinatorError> {
        if store.log().kind != LogKind::Write {
            return Err(CoordinatorError::InvalidHistory(
                "business coordinator requires Write log",
            ));
        }
        let ledger = Ledger {
            log: store.log().clone(),
            head: None,
            entries: HashMap::new(),
            roots: HashMap::new(),
            limits,
            active: HashMap::new(),
            parameter_bytes: 0,
            parameter_budget,
        };
        let mut journal = Journal::open(store, ledger).await?;
        for entry in journal.state.entries.values_mut() {
            if entry.state == CommandState::Executing {
                entry.state = CommandState::Uncertain;
            }
        }
        Ok(Self { journal })
    }
    /// Sum of retained request parameter lengths, excluding bounded metadata
    /// and transient serialization/adapter buffers; not a process memory metric.
    pub fn retained_parameter_bytes(&self) -> usize {
        self.journal.state.parameter_bytes
    }
    /// Stores once or returns the unchanged durable receipt for an exact retry.
    /// Capacity exhaustion preserves old identities rather than evicting them.
    pub async fn submit(
        &mut self,
        request: BusinessActionRequest,
    ) -> Result<Receipt, CoordinatorError> {
        self.journal.ensure_running()?;
        if let Some(entry) = self.journal.state.admission(&request)? {
            return Ok(entry.receipt(true));
        }
        let id = request.id().clone();
        self.journal
            .commit(
                Record::of(&BusinessActionAudit::requested(request)).map_err(|_| {
                    CoordinatorError::InvalidHistory("business record does not encode")
                })?,
            )
            .await?;
        self.receipt(&id, false)
    }
    /// Seals one decision against the original request and trusted current state.
    /// Further reviews reuse the decision; they never reapprove or dispatch it.
    pub async fn review(
        &mut self,
        id: &CommandId,
        policy: Option<&BusinessActionPolicy>,
        state: &BusinessActionReview,
        gateway: ActorId,
    ) -> Result<Receipt, CoordinatorError> {
        self.journal.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        if entry.state != CommandState::Pending {
            return Ok(entry.receipt(true));
        }
        let mut state = state.clone();
        state.ownership_ok &= !self
            .journal
            .state
            .active
            .contains_key(entry.request.target());
        let decision = BusinessActionAudit::reviewed(
            entry.root.clone(),
            &entry.request,
            policy,
            &state,
            gateway,
        )?;
        self.journal
            .commit(
                Record::of(&decision).map_err(|_| {
                    CoordinatorError::InvalidHistory("business record does not encode")
                })?,
            )
            .await?;
        self.receipt(id, false)
    }
    /// Immutable original intent for guard revalidation by the application.
    pub fn request(&self, id: &CommandId) -> Option<&BusinessActionRequest> {
        self.journal.state.entries.get(id).map(|e| &e.request)
    }
    /// Returns a historical durable receipt without changing journal state.
    pub fn lookup(&self, id: &CommandId) -> Option<Receipt> {
        self.journal.state.entries.get(id).map(|e| e.receipt(true))
    }
    /// Returns storage to the composition root for graceful close.
    pub fn into_store(self) -> L {
        self.journal.into_store()
    }
    fn receipt(&self, id: &CommandId, duplicate: bool) -> Result<Receipt, CoordinatorError> {
        self.journal
            .state
            .entries
            .get(id)
            .map(|e| e.receipt(duplicate))
            .ok_or(CoordinatorError::InvalidHistory(
                "append has no business ledger entry",
            ))
    }
}
