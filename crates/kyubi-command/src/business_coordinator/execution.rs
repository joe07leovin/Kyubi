use super::*;
use crate::business::{BusinessReadbackVerifier, BusinessWrite, BusinessWriteOutcome};
use kyubi_adapter_contract::submission::{IdentityPart, Operation};
use kyubi_business::business_action::BusinessActionObservation;
use kyubi_business::business_execution::{
    BusinessExecutionEvent as Event, BusinessExecutionRecord as Audit,
    BusinessExecutionResult as Outcome,
};
use kyubi_command_contract::write::{NotSentReason, WriteTimeout};
use std::num::NonZeroU32;

impl Ledger {
    pub(super) fn execution(
        &mut self,
        envelope: &Envelope,
        audit: &Audit,
    ) -> Result<(), CoordinatorError> {
        let root = audit.request_ref();
        if root.log != self.log {
            return Err(CoordinatorError::InvalidHistory(
                "foreign business execution",
            ));
        }
        let id = self
            .roots
            .get(&root.seq)
            .ok_or(CoordinatorError::InvalidHistory(
                "execution has no business request",
            ))?;
        let entry = self
            .entries
            .get_mut(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        let target = entry.request.target().clone();
        match audit.event() {
            Event::ManualCheckRequired { previous } => {
                if previous != &entry.latest
                    || self.active.get(&target) != Some(id)
                    || !matches!(
                        entry.state,
                        CommandState::Executing
                            | CommandState::AwaitingReadback
                            | CommandState::Uncertain
                    )
                    || entry.started_at.is_none_or(|at| audit.at() < at)
                {
                    return Err(CoordinatorError::InvalidHistory(
                        "invalid uncertain business target release",
                    ));
                }
                entry.state = CommandState::Uncertain;
                self.active.remove(&target);
            }
            Event::Intent { approval, baseline } => {
                if entry.state != CommandState::Approved
                    || approval != &entry.latest
                    || self.active.contains_key(&target)
                    || entry.observation.as_ref() != Some(&baseline.record)
                    || baseline.revision != *entry.request.expected()
                    || audit.at() < entry.request.context().received_at
                    || audit.at() < entry.request.context().issued_at
                    || audit.at() >= entry.request.context().expires_at
                {
                    return Err(CoordinatorError::InvalidHistory(
                        "invalid business target claim",
                    ));
                }
                entry.baseline = Some(baseline.clone());
                entry.started_at = Some(audit.at());
                entry.state = CommandState::Executing;
                self.active.insert(target, id.clone());
            }
            Event::Outcome { previous, result } => {
                if previous != &entry.latest
                    || self.active.get(&target) != Some(id)
                    || !matches!(
                        entry.state,
                        CommandState::Executing | CommandState::AwaitingReadback
                    )
                    || (entry.state == CommandState::AwaitingReadback
                        && *result != Outcome::Uncertain)
                    || entry.started_at.is_none_or(|at| audit.at() < at)
                {
                    return Err(CoordinatorError::InvalidHistory(
                        "invalid business execution outcome",
                    ));
                }
                entry.state = match result {
                    Outcome::Accepted(_) => CommandState::AwaitingReadback,
                    Outcome::Uncertain => CommandState::Uncertain,
                    _ => {
                        self.active.remove(&target);
                        CommandState::Failed
                    }
                };
            }
            Event::Confirmed { previous, evidence } => {
                let baseline = entry
                    .baseline
                    .as_ref()
                    .ok_or(CoordinatorError::InvalidHistory(
                        "missing business baseline",
                    ))?;
                // Reopen normalizes an orphan intent to Uncertain. Confirmation
                // must also replay from that original intent on later restarts.
                if previous != &entry.latest
                    || self.active.get(&target) != Some(id)
                    || !matches!(
                        entry.state,
                        CommandState::Executing
                            | CommandState::AwaitingReadback
                            | CommandState::Uncertain
                    )
                    || evidence.record.log != baseline.record.log
                    || evidence.record.seq <= baseline.record.seq
                    || evidence.config_digest != baseline.config_digest
                    || entry.started_at.is_none_or(|at| evidence.received_at < at)
                {
                    return Err(CoordinatorError::InvalidHistory(
                        "invalid business confirmation",
                    ));
                }
                entry.state = CommandState::Confirmed;
                self.active.remove(&target);
            }
        }
        entry.latest = RecordRef {
            log: self.log.clone(),
            seq: envelope.id(),
        };
        Ok(())
    }
}
impl<L: LogStore> BusinessCoordinator<L> {
    /// Fresh review and durable resource claim. A Pending request can yield one
    /// attempt; retries and historical approvals never dispatch.
    pub async fn begin(
        &mut self,
        id: &CommandId,
        policy: Option<&BusinessActionPolicy>,
        state: &BusinessActionReview,
        gateway: ActorId,
        timeout: WriteTimeout,
    ) -> Result<(Receipt, Option<BusinessWrite>), CoordinatorError> {
        self.journal.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        if entry.state != CommandState::Pending {
            return Ok((entry.receipt(true), None));
        }
        let reviewed = self.review(id, policy, state, gateway.clone()).await?;
        if reviewed.state != CommandState::Approved {
            return Ok((reviewed, None));
        }
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        let operation = BusinessWrite::from_request(&entry.request, timeout);
        let baseline = BusinessEvidence::from_observation(state.observation.as_ref().ok_or(
            CoordinatorError::InvalidHistory("missing business baseline"),
        )?)?;
        let audit = Audit::new(
            entry.root.clone(),
            gateway,
            state.now,
            Event::Intent {
                approval: entry.latest.clone(),
                baseline,
            },
        )?;
        self.journal
            .commit(
                Record::of(&audit).map_err(|_| {
                    CoordinatorError::InvalidHistory("business record does not encode")
                })?,
            )
            .await?;
        Ok((self.receipt(id, false)?, Some(operation)))
    }
    /// Seals one native outcome. Possible dispatch retains resource ownership.
    pub async fn finish(
        &mut self,
        id: &CommandId,
        outcome: BusinessWriteOutcome,
        by: ActorId,
        now: TimestampMs,
    ) -> Result<Receipt, CoordinatorError> {
        self.journal.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        if !matches!(
            entry.state,
            CommandState::Executing | CommandState::AwaitingReadback
        ) || (entry.state == CommandState::AwaitingReadback
            && outcome != BusinessWriteOutcome::Uncertain)
        {
            return Ok(entry.receipt(true));
        }
        let result = match outcome {
            BusinessWriteOutcome::Accepted { receipt } => Outcome::Accepted(receipt),
            BusinessWriteOutcome::Rejected(code) => Outcome::Rejected(code),
            BusinessWriteOutcome::PreconditionFailed => Outcome::PreconditionFailed,
            BusinessWriteOutcome::Uncertain => Outcome::Uncertain,
            BusinessWriteOutcome::NotSent(reason) => Outcome::NotSent(
                IdentityPart::new(match reason {
                    NotSentReason::NotConnected => "not-connected",
                    NotSentReason::UnsupportedTarget => "unsupported-target",
                    NotSentReason::InvalidValue => "invalid-value",
                    NotSentReason::DeadlineExpired => "deadline-expired",
                    NotSentReason::Fenced => "fenced",
                    NotSentReason::Reseed => "reseed",
                })
                .map_err(|_| kyubi_core::ValueError::InvalidBusiness)?,
            ),
        };
        let audit = Audit::new(
            entry.root.clone(),
            by,
            now,
            Event::Outcome {
                previous: entry.latest.clone(),
                result,
            },
        )?;
        self.journal
            .commit(
                Record::of(&audit).map_err(|_| {
                    CoordinatorError::InvalidHistory("business record does not encode")
                })?,
            )
            .await?;
        self.receipt(id, false)
    }
    /// Confirms fresh normal-source evidence using the adapter's pure matcher.
    /// The runtime must resolve the exact observation from verified WAL storage.
    pub async fn confirm(
        &mut self,
        id: &CommandId,
        observation: &BusinessActionObservation,
        verifier: &dyn BusinessReadbackVerifier,
        by: ActorId,
        now: TimestampMs,
        max_age_ms: NonZeroU32,
    ) -> Result<Option<Receipt>, CoordinatorError> {
        self.journal.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        let Some(baseline) = &entry.baseline else {
            return Ok(None);
        };
        let value = &observation.observation;
        let target = entry.request.target();
        let age = i128::from(now.get()) - i128::from(value.received_at.get());
        if !matches!(
            entry.state,
            CommandState::AwaitingReadback | CommandState::Uncertain
        ) || self.journal.state.active.get(target) != Some(id)
            || age < 0
            || age > i128::from(max_age_ms.get())
            || observation.record.log != baseline.record.log
            || observation.record.seq <= baseline.record.seq
            || value.config_digest != baseline.config_digest
            || value.operation != Operation::Upsert
            || value.validate().is_err()
            || value.identity.scope != target.scope
            || value.identity.instance != target.instance
            || value.identity.entity_kind != target.entity_kind
            || value.identity.external_id != target.external_id
            || entry.started_at.is_none_or(|at| value.received_at < at)
            || !verifier.confirms(&entry.request, value)
        {
            return Ok(None);
        }
        let audit = Audit::new(
            entry.root.clone(),
            by,
            now,
            Event::Confirmed {
                previous: entry.latest.clone(),
                evidence: BusinessEvidence::from_observation(observation)?,
            },
        )?;
        self.journal
            .commit(
                Record::of(&audit).map_err(|_| {
                    CoordinatorError::InvalidHistory("business record does not encode")
                })?,
            )
            .await?;
        Ok(Some(self.receipt(id, false)?))
    }
    /// Seal one manual-check record before releasing an expired uncertain/readback claim.
    pub async fn release_uncertain(
        &mut self,
        now: TimestampMs,
        timeout: std::num::NonZeroU64,
        by: ActorId,
    ) -> Result<Vec<Receipt>, CoordinatorError> {
        self.journal.ensure_running()?;
        let due: Vec<_> = self
            .journal
            .state
            .active
            .values()
            .filter_map(|id| {
                let e = self.journal.state.entries.get(id)?;
                crate::ledger::claim_expired(e.state, e.started_at, now, timeout)
                    .then(|| (id.clone(), e.root.clone(), e.latest.clone()))
            })
            .collect();
        let mut receipts = Vec::new();
        for (id, root, previous) in due {
            self.journal
                .commit(
                    Record::of(&Audit::new(
                        root,
                        by.clone(),
                        now,
                        Event::ManualCheckRequired { previous },
                    )?)
                    .map_err(|_| {
                        CoordinatorError::InvalidHistory("business record does not encode")
                    })?,
                )
                .await?;
            receipts.push(self.receipt(&id, false)?);
        }
        Ok(receipts)
    }
    /// Outstanding resource claims, including uncertain attempts after restart.
    pub fn active(&self) -> Vec<(CommandId, CommandState, TimestampMs)> {
        self.journal
            .state
            .active
            .values()
            .filter_map(|id| {
                self.journal
                    .state
                    .entries
                    .get(id)
                    .and_then(|entry| entry.started_at.map(|at| (id.clone(), entry.state, at)))
            })
            .collect()
    }
}
