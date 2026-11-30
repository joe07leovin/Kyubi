use crate::journal::Journal;
use crate::ledger::{Entry, Ledger};
use kyubi_command_contract::write::{NativeWrite, WriteOutcome, WriteTimeout};

use crate::{CommandState, LedgerLimits};
use kyubi_command_contract::command::{
    CommandAudit, CommandId, CommandPolicy, CommandRequest, CommandReview,
};
use kyubi_command_contract::command::{CommandObservation, CommandRefusal};
use kyubi_command_contract::command_execution::{
    CancelReason, CommandExecutionRecord, ExecutionEvent, ExecutionResult,
};
use kyubi_core::{ActorId, LogStore, LogStoreError, Record, RecordRef, ValueError};
use kyubi_core::{Hash32, TimestampMs};

/// A durable request/review receipt, or the receipt reused for a duplicate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// The original request, unchanged by a delivery retry.
    pub request: RecordRef,
    /// The latest durably recorded review/request.
    pub latest: RecordRef,
    /// Historical review state; never an execution permit.
    pub state: CommandState,
    /// True means no new record was appended for this call.
    pub duplicate: bool,
}
impl Receipt {
    fn of(entry: &Entry, duplicate: bool) -> Self {
        Self {
            request: entry.root.clone(),
            latest: entry.latest.clone(),
            state: entry.state,
            duplicate,
        }
    }
}
/// What [`CommandCoordinator::dispatch`] decided for one approved command.
#[derive(Debug)]
pub enum Dispatch {
    /// Claimed and sealed: send this now, exactly once.
    Send(Receipt, NativeWrite),
    /// The point is still busy with an earlier write; ask again later.
    Wait,
    /// Nothing to send: already handled, or cancelled now (the receipt says which).
    Done(Receipt),
}
/// Shared coordinator failure; no protocol-specific error reaches this layer.
#[derive(Debug, thiserror::Error)]
pub enum CoordinatorError {
    /// Reuse of an identity for different intent.
    #[error("command id already belongs to different intent")]
    Conflict,
    /// Retained identity capacity exhausted; no eviction is performed.
    #[error("command identity capacity reached")]
    Capacity,
    /// Business parameter retention exceeded the configured aggregate budget.
    #[error("business parameter byte budget reached; increase the budget before retrying")]
    ParameterCapacity,
    /// A side record its owner does not take now; nothing was appended.
    #[error("side record refused: {0}")]
    Refused(String),
    /// No matching durable request.
    #[error("unknown command request")]
    UnknownRequest,
    /// A storage failure/cancelled append made further mutation unsafe.
    #[error("command coordinator stopped; reopen and reconcile")]
    Stopped,
    /// The chain or command lifecycle is invalid.
    #[error("invalid command history: {0}")]
    InvalidHistory(&'static str),
    /// Persisting or replaying through the log port failed.
    #[error("command audit storage failed")]
    Storage(#[from] LogStoreError),
    /// A bounded request/review value is invalid.
    #[error("invalid command review")]
    Value(#[from] ValueError),
}
/// Owns request dedupe and durable review transitions behind the LogStore port.
///
/// This component never receives a WriteDriver, connects to a device, or turns
/// historical approval into an automatic write. Replayed approval is data.
pub struct CommandCoordinator<L: LogStore> {
    journal: Journal<L, Ledger>,
}
impl<L: LogStore> CommandCoordinator<L> {
    /// Replays/validates the complete bounded identity ledger before accepting
    /// requests. Capacity or malformed history fails closed at startup.
    pub async fn open(store: L, limits: LedgerLimits) -> Result<Self, CoordinatorError> {
        Self::open_with(store, limits, None).await
    }
    /// [`Self::open`], with the owner of other records sealed in the same log ([`SideRecords`]):
    /// they replay in log order with the commands, and [`Self::seal`] appends them.
    ///
    /// # Errors
    /// As [`Self::open`], and a side record that does not hold.
    pub async fn open_with(
        store: L,
        limits: LedgerLimits,
        side: Option<Box<dyn crate::SideRecords>>,
    ) -> Result<Self, CoordinatorError> {
        let ledger = Ledger::new(store.log().clone(), limits, side)?;
        let mut journal = Journal::open(store, ledger).await?;
        // Replayed in-flight attempts retain ownership and never dispatch again.
        for entry in journal.state.entries.values_mut() {
            if entry.state == CommandState::Executing {
                entry.state = CommandState::Uncertain;
            }
        }
        Ok(Self { journal })
    }
    /// Seal one side record (see [`Self::open_with`]) in order with the commands. Its owner
    /// checks it against the state right before the append, under this exclusive borrow, so
    /// what was checked is what is sealed; a record it does not take is refused and nothing is
    /// appended.
    ///
    /// # Errors
    /// [`CoordinatorError::Refused`] with the owner's reason (the coordinator keeps running), or
    /// storage.
    pub async fn seal(&mut self, record: Record) -> Result<(), CoordinatorError> {
        self.ensure_running()?;
        match self.journal.state.side_admits(&record) {
            Some(Ok(())) => self.commit(record).await,
            Some(Err(reason)) => Err(CoordinatorError::Refused(reason)),
            None => Err(CoordinatorError::Refused(
                "the record is not one a side owner takes".into(),
            )),
        }
    }
    /// Cancel an approved command that no longer passes a check made outside the command
    /// policy (its approver's key or role was withdrawn, its approval policy changed): sealed as
    /// rechecked with `refusal`, never sent.
    ///
    /// # Errors
    /// Unknown id, or storage.
    pub async fn withdraw(
        &mut self,
        id: &CommandId,
        refusal: CommandRefusal,
        by: ActorId,
        now: TimestampMs,
    ) -> Result<Receipt, CoordinatorError> {
        self.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        if entry.state != CommandState::Approved {
            return Ok(Receipt::of(entry, true));
        }
        self.cancel(id, CancelReason::Rechecked(refusal), by, now)
            .await?;
        self.receipt(id, false)
    }
    /// Stores new intent, or reuses the receipt for an identical delivery.
    /// Only gateway receive time may differ on an otherwise identical retry.
    pub async fn submit(&mut self, request: CommandRequest) -> Result<Receipt, CoordinatorError> {
        self.ensure_running()?;
        if let Some(entry) = self.journal.state.admission(&request)? {
            return Ok(Receipt::of(entry, true));
        }
        let id = request.id().clone();
        self.commit(
            Record::of(&CommandAudit::requested(request))
                .map_err(|_| CoordinatorError::InvalidHistory("command record does not encode"))?,
        )
        .await?;
        self.receipt(&id, false)
    }
    /// Reviews the original sealed request once, using shared core policy.
    /// Repeated review returns its existing receipt without appending another
    /// approval. Authentication/guard acquisition remain injected by the caller.
    pub async fn review(
        &mut self,
        id: &CommandId,
        policy: Option<&CommandPolicy>,
        state: &CommandReview,
        gateway: ActorId,
    ) -> Result<Receipt, CoordinatorError> {
        self.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        if entry.state != CommandState::Pending {
            return Ok(Receipt::of(entry, true));
        }
        let audit =
            CommandAudit::reviewed(entry.root.clone(), &entry.request, policy, state, gateway)?;
        self.commit(
            Record::of(&audit)
                .map_err(|_| CoordinatorError::InvalidHistory("command record does not encode"))?,
        )
        .await?;
        self.receipt(id, false)
    }
    /// Atomically review and claim the target. Only a fresh Pending request can
    /// yield an operation; historical approvals and retries never dispatch.
    pub async fn begin(
        &mut self,
        id: &CommandId,
        policy: Option<&CommandPolicy>,
        state: &CommandReview,
        gateway: ActorId,
        timeout: WriteTimeout,
    ) -> Result<(Receipt, Option<NativeWrite>), CoordinatorError> {
        self.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        if entry.state != CommandState::Pending {
            return Ok((Receipt::of(entry, true), None));
        }
        if self
            .journal
            .state
            .active
            .contains_key(&entry.request.target().id())
        {
            let audit = CommandAudit::denied(
                entry.root.clone(),
                &entry.request,
                gateway,
                state.now,
                CommandRefusal::TargetBusy,
            )?;
            self.commit(
                Record::of(&audit).map_err(|_| {
                    CoordinatorError::InvalidHistory("command record does not encode")
                })?,
            )
            .await?;
            return Ok((self.receipt(id, false)?, None));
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
        let operation = NativeWrite::from_request(&entry.request, timeout);
        let event = ExecutionEvent::Attempt {
            id: id.clone(),
            approval: entry.latest.clone(),
            baseline: state
                .observation
                .clone()
                .ok_or(CoordinatorError::InvalidHistory("missing baseline"))?,
        };
        self.execution(gateway, state.now, event).await?;
        Ok((self.receipt(id, false)?, Some(operation)))
    }
    /// Stores a request when no other request for the same point waits for approval. With
    /// `replace`, the waiting one is cancelled (sealed) and this one waits for a fresh
    /// approval; without it, this one is refused as busy. A delivery retry is a duplicate.
    ///
    /// # Errors
    /// As [`Self::submit`].
    pub async fn submit_one(
        &mut self,
        request: CommandRequest,
        replace: bool,
        gateway: ActorId,
    ) -> Result<Receipt, CoordinatorError> {
        self.ensure_running()?;
        if let Some(entry) = self.journal.state.admission(&request)? {
            return Ok(Receipt::of(entry, true));
        }
        let now = request.context().received_at;
        let waiting = self.waiting(&request.target().id());
        if let Some(other) = &waiting
            && replace
        {
            self.cancel(other, CancelReason::Replaced, gateway.clone(), now)
                .await?;
        }
        let receipt = self.submit(request.clone()).await?;
        if waiting.is_some() && !replace {
            let audit = CommandAudit::denied(
                receipt.request.clone(),
                &request,
                gateway,
                now,
                CommandRefusal::TargetBusy,
            )?;
            self.commit(
                Record::of(&audit).map_err(|_| {
                    CoordinatorError::InvalidHistory("command record does not encode")
                })?,
            )
            .await?;
            return self.receipt(request.id(), false);
        }
        Ok(receipt)
    }
    /// The request waiting for approval on this point, if any.
    pub fn waiting(&self, point: &kyubi_core::ChannelId) -> Option<CommandId> {
        self.journal
            .state
            .entries
            .iter()
            .find(|(_, e)| e.state == CommandState::Pending && &e.request.target().id() == point)
            .map(|(id, _)| id.clone())
    }
    /// An approver refuses a waiting request; sealed, it can never be sent.
    ///
    /// # Errors
    /// Unknown request, or storage.
    pub async fn refuse(
        &mut self,
        id: &CommandId,
        approver: ActorId,
        now: TimestampMs,
    ) -> Result<Receipt, CoordinatorError> {
        self.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        if entry.state != CommandState::Pending {
            return Ok(Receipt::of(entry, true));
        }
        let audit = CommandAudit::denied(
            entry.root.clone(),
            &entry.request,
            approver,
            now,
            CommandRefusal::RefusedByApprover,
        )?;
        self.commit(
            Record::of(&audit)
                .map_err(|_| CoordinatorError::InvalidHistory("command record does not encode"))?,
        )
        .await?;
        self.receipt(id, false)
    }
    /// Sends an approved command if it still may be sent: before its expiry (never late), with
    /// its point free, and passing every check again with fresh evidence. Otherwise it is
    /// cancelled and sealed, or left waiting while the point is busy.
    ///
    /// # Errors
    /// Unknown request, or storage.
    pub async fn dispatch(
        &mut self,
        id: &CommandId,
        policy: Option<&CommandPolicy>,
        state: &CommandReview,
        gateway: ActorId,
        timeout: WriteTimeout,
    ) -> Result<Dispatch, CoordinatorError> {
        self.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        if entry.state != CommandState::Approved {
            return Ok(Dispatch::Done(Receipt::of(entry, true)));
        }
        if state.now >= entry.request.context().expires_at {
            self.cancel(id, CancelReason::Expired, gateway, state.now)
                .await?;
            return Ok(Dispatch::Done(self.receipt(id, false)?));
        }
        if self
            .journal
            .state
            .active
            .contains_key(&entry.request.target().id())
        {
            return Ok(Dispatch::Wait);
        }
        if let Err(refusal) = kyubi_command_contract::command::review(&entry.request, policy, state)
        {
            self.cancel(id, CancelReason::Rechecked(refusal), gateway, state.now)
                .await?;
            return Ok(Dispatch::Done(self.receipt(id, false)?));
        }
        let operation = NativeWrite::from_request(&entry.request, timeout);
        // A business write has no device reading to start from.
        let event = if entry.request.is_business() {
            ExecutionEvent::Sending {
                id: id.clone(),
                approval: entry.latest.clone(),
            }
        } else {
            ExecutionEvent::Attempt {
                id: id.clone(),
                approval: entry.latest.clone(),
                baseline: state
                    .observation
                    .clone()
                    .ok_or(CoordinatorError::InvalidHistory("missing baseline"))?,
            }
        };
        self.execution(gateway, state.now, event).await?;
        Ok(Dispatch::Send(self.receipt(id, false)?, operation))
    }
    /// Seals the cancellation of every request or approval whose expiry has passed.
    ///
    /// # Errors
    /// Storage.
    pub async fn cancel_expired(
        &mut self,
        now: TimestampMs,
        by: ActorId,
    ) -> Result<Vec<Receipt>, CoordinatorError> {
        self.cancel_where(CancelReason::Expired, now, by, |e| {
            matches!(e.state, CommandState::Pending | CommandState::Approved)
                && now >= e.request.context().expires_at
        })
        .await
    }
    /// After a restart, approvals that were never sent are cancelled and sealed: an old
    /// approval is never a permit to send. Requests still waiting for approval stay.
    ///
    /// # Errors
    /// Storage.
    pub async fn cancel_unsent(
        &mut self,
        now: TimestampMs,
        by: ActorId,
    ) -> Result<Vec<Receipt>, CoordinatorError> {
        self.cancel_where(CancelReason::Restarted, now, by, |e| {
            e.state == CommandState::Approved
        })
        .await
    }
    async fn cancel_where(
        &mut self,
        reason: CancelReason,
        now: TimestampMs,
        by: ActorId,
        due: impl Fn(&Entry) -> bool,
    ) -> Result<Vec<Receipt>, CoordinatorError> {
        self.ensure_running()?;
        let mut ids: Vec<_> = self
            .journal
            .state
            .entries
            .iter()
            .filter(|(_, e)| due(e))
            .map(|(id, e)| (e.latest.seq, id.clone()))
            .collect();
        ids.sort_by_key(|(seq, _)| *seq);
        let mut receipts = Vec::with_capacity(ids.len());
        for (_, id) in ids {
            self.cancel(&id, reason, by.clone(), now).await?;
            receipts.push(self.receipt(&id, false)?);
        }
        Ok(receipts)
    }
    async fn cancel(
        &mut self,
        id: &CommandId,
        reason: CancelReason,
        by: ActorId,
        now: TimestampMs,
    ) -> Result<(), CoordinatorError> {
        let previous = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?
            .latest
            .clone();
        self.execution(
            by,
            now,
            ExecutionEvent::Cancelled {
                id: id.clone(),
                previous,
                reason,
            },
        )
        .await
    }
    /// Written commands still waiting to show whether the process followed: id, point and when
    /// the read-back confirmed it.
    pub fn settling(&self) -> Vec<(CommandId, kyubi_core::ChannelId, TimestampMs)> {
        self.journal
            .state
            .entries
            .iter()
            .filter(|(_, e)| e.state == CommandState::Confirmed)
            .filter_map(|(id, e)| Some((id.clone(), e.request.target().id(), e.confirmed_at?)))
            .collect()
    }
    /// After the read-back, whether the paired process value followed: `pv` within `tolerance`
    /// of the target, read after the write was sent, seals `Reached`; none by
    /// `settle_ms` after the confirmation seals `NotReached`. Otherwise nothing yet.
    ///
    /// # Errors
    /// Unknown request, or storage.
    pub async fn settle(
        &mut self,
        id: &CommandId,
        pv: Option<(CommandObservation, kyubi_core::PayloadEncoding)>,
        tolerance: f64,
        settle_ms: u32,
        by: ActorId,
        now: TimestampMs,
    ) -> Result<Option<Receipt>, CoordinatorError> {
        self.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        let Some(confirmed) = entry.confirmed_at else {
            return Ok(None);
        };
        if entry.state != CommandState::Confirmed {
            return Ok(None);
        }
        let target = kyubi_command_contract::command::value::number(
            entry.request.target().encoding,
            entry.request.value(),
        );
        let Some(sent) = entry.started_at else {
            return Ok(None);
        };
        let previous = entry.latest.clone();
        if let Some((pv, _)) = pv.filter(|(pv, encoding)| {
            pv.at >= sent
                && pv.at <= now
                && pv.quality == Some(kyubi_core::QualityClass::Good)
                && target
                    .zip(kyubi_command_contract::command::value::number(
                        *encoding, pv.value,
                    ))
                    .is_some_and(|(target, pv)| (pv - target).abs() <= tolerance)
        }) {
            self.execution(
                by,
                now,
                ExecutionEvent::Reached {
                    id: id.clone(),
                    previous,
                    observation: pv,
                },
            )
            .await?;
            return Ok(Some(self.receipt(id, false)?));
        }
        if i128::from(now.get()) - i128::from(confirmed.get()) >= i128::from(settle_ms) {
            self.execution(
                by,
                now,
                ExecutionEvent::NotReached {
                    id: id.clone(),
                    previous,
                },
            )
            .await?;
            return Ok(Some(self.receipt(id, false)?));
        }
        Ok(None)
    }
    /// A business system created the record a business write asked for, and named it: sealed as
    /// written; the id is read back next ([`Self::found`]).
    ///
    /// # Errors
    /// Unknown request, or storage.
    pub async fn finish_created(
        &mut self,
        id: &CommandId,
        external_id: &str,
        by: ActorId,
        now: TimestampMs,
    ) -> Result<Receipt, CoordinatorError> {
        self.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        if entry.state != CommandState::Executing || !entry.request.is_business() {
            return self.receipt(id, true);
        }
        let event = ExecutionEvent::Result {
            id: id.clone(),
            previous: entry.latest.clone(),
            outcome: ExecutionResult::Created(external_id.to_owned()),
            note: "created by the business system; its id is read back next".into(),
        };
        self.execution(by, now, event).await?;
        self.receipt(id, false)
    }
    /// The business reader recorded the created record's id: sealed as reached.
    ///
    /// # Errors
    /// Unknown request, or storage.
    pub async fn found(
        &mut self,
        id: &CommandId,
        record: RecordRef,
        external_id: &str,
        by: ActorId,
        now: TimestampMs,
    ) -> Result<Option<Receipt>, CoordinatorError> {
        self.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        if entry.state != CommandState::Confirmed || entry.created.as_deref() != Some(external_id) {
            return Ok(None);
        }
        let event = ExecutionEvent::Found {
            id: id.clone(),
            previous: entry.latest.clone(),
            record,
            external_id: external_id.to_owned(),
        };
        self.execution(by, now, event).await?;
        Ok(Some(self.receipt(id, false)?))
    }
    /// Business writes created and still waiting for their id to be read back: id, the id the
    /// system gave, and when it was created.
    pub fn awaiting_record(&self) -> Vec<(CommandId, String, TimestampMs)> {
        self.journal
            .state
            .entries
            .iter()
            .filter(|(_, e)| e.state == CommandState::Confirmed)
            .filter_map(|(id, e)| Some((id.clone(), e.created.clone()?, e.confirmed_at?)))
            .collect()
    }
    /// Who asked for the command a receipt belongs to, and its id.
    pub fn request_of(&self, receipt: &Receipt) -> Option<(String, String)> {
        self.journal
            .state
            .entries
            .iter()
            .find(|(_, e)| e.root == receipt.request)
            .map(|(id, e)| {
                (
                    e.request.context().by.as_str().to_owned(),
                    id.as_str().to_owned(),
                )
            })
    }
    /// Approved commands not yet sent, oldest approval first.
    pub fn approved(&self) -> Vec<CommandId> {
        let mut ids: Vec<_> = self
            .journal
            .state
            .entries
            .iter()
            .filter(|(_, e)| e.state == CommandState::Approved)
            .map(|(id, e)| (e.latest.seq, id.clone()))
            .collect();
        ids.sort_by_key(|(seq, _)| *seq);
        ids.into_iter().map(|(_, id)| id).collect()
    }
    /// Persists one driver outcome. Native acceptance retains the target claim.
    pub async fn finish(
        &mut self,
        id: &CommandId,
        outcome: WriteOutcome,
        note: &str,
        by: ActorId,
        now: TimestampMs,
    ) -> Result<Receipt, CoordinatorError> {
        self.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        if !matches!(
            entry.state,
            CommandState::Executing | CommandState::AwaitingReadback
        ) {
            return self.receipt(id, true);
        }
        if entry.state == CommandState::AwaitingReadback && outcome != WriteOutcome::Uncertain {
            return self.receipt(id, true);
        }
        let business = entry.request.is_business();
        let outcome = match outcome {
            // A business write is reached only through the id the system gave; an id that is no
            // plain short text, or an acceptance with no id, cannot be read back: uncertain.
            // The id's length is bounded by the gateway's setting before it gets here.
            WriteOutcome::Created(external) if business && plain_id(&external) => {
                ExecutionResult::Created(external)
            }
            WriteOutcome::Created(_) => ExecutionResult::Uncertain,
            WriteOutcome::Accepted(_) if business => ExecutionResult::Uncertain,
            WriteOutcome::Accepted(n) => ExecutionResult::Accepted(n.get()),
            WriteOutcome::Rejected(n) => ExecutionResult::Rejected(n.get()),
            // The controller's own refusal, kept by its neutral code (never a protocol's).
            WriteOutcome::Refused(why) => ExecutionResult::Rejected(why.code()),
            WriteOutcome::Uncertain => ExecutionResult::Uncertain,
            WriteOutcome::NotSent(_) => ExecutionResult::NotSent,
        };
        let event = ExecutionEvent::Result {
            id: id.clone(),
            previous: entry.latest.clone(),
            outcome,
            note: note.into(),
        };
        self.execution(by, now, event).await?;
        self.receipt(id, false)
    }
    /// Confirms only a fresh, Good, newer normal-source reading of this exact value.
    pub async fn confirm(
        &mut self,
        id: &CommandId,
        observation: CommandObservation,
        by: ActorId,
        now: TimestampMs,
        max_age_ms: u32,
    ) -> Result<Option<Receipt>, CoordinatorError> {
        self.confirm_within(id, observation, by, now, max_age_ms, 0.0)
            .await
    }
    /// Confirms only a fresh, Good, newer normal-source reading of this value within the
    /// point's one `tolerance` (hole 35); a reading inside it but not exact is sealed with the
    /// tolerance it was judged by.
    pub async fn confirm_within(
        &mut self,
        id: &CommandId,
        observation: CommandObservation,
        by: ActorId,
        now: TimestampMs,
        max_age_ms: u32,
        tolerance: f64,
    ) -> Result<Option<Receipt>, CoordinatorError> {
        self.ensure_running()?;
        let entry = self
            .journal
            .state
            .entries
            .get(id)
            .ok_or(CoordinatorError::UnknownRequest)?;
        let age = i128::from(now.get()) - i128::from(observation.at.get());
        if !matches!(
            entry.state,
            CommandState::AwaitingReadback | CommandState::Uncertain
        ) || self.journal.state.active.get(&entry.request.target().id()) != Some(id)
            || age < 0
            || age > i128::from(max_age_ms)
            || observation.quality != Some(kyubi_core::QualityClass::Good)
            || observation.channel != entry.request.target().id()
            || !kyubi_command_contract::command::value::within(
                entry.request.target().encoding,
                observation.value,
                entry.request.value(),
                tolerance,
            )
            || entry.baseline.as_ref().is_none_or(|b| {
                observation.record.log != b.record.log || observation.record.seq <= b.record.seq
            })
            || entry.started_at.is_none_or(|at| observation.at < at)
        {
            return Ok(None);
        }
        let event = if observation.value == entry.request.value() {
            ExecutionEvent::Confirmed {
                id: id.clone(),
                previous: entry.latest.clone(),
                observation,
            }
        } else {
            ExecutionEvent::ConfirmedWithin {
                id: id.clone(),
                previous: entry.latest.clone(),
                observation,
                tolerance: tolerance.to_bits(),
            }
        };
        self.execution(by, now, event).await?;
        Ok(Some(self.receipt(id, false)?))
    }
    /// Audits refused transport input without inventing a sensor/command value.
    pub async fn reject_ingress(
        &mut self,
        by: ActorId,
        id: Option<CommandId>,
        digest: Hash32,
        reason: &str,
        now: TimestampMs,
    ) -> Result<(), CoordinatorError> {
        self.ensure_running()?;
        self.execution(
            by,
            now,
            ExecutionEvent::IngressRefused {
                id,
                digest,
                reason: reason.into(),
            },
        )
        .await
    }
    /// The reading a command was approved against (compare-before-write, write-ownership.md 6).
    pub fn approved_against(&self, id: &CommandId) -> Option<&CommandObservation> {
        self.journal
            .state
            .entries
            .get(id)
            .and_then(|e| e.observation.as_ref())
    }
    /// Whether a command still owns this point (sent, not yet read back or released).
    pub fn busy(&self, point: &kyubi_core::ChannelId) -> bool {
        self.journal.state.active.contains_key(point)
    }
    /// The reading a sent command started from.
    pub fn baseline(&self, id: &CommandId) -> Option<&CommandObservation> {
        self.journal
            .state
            .entries
            .get(id)
            .and_then(|e| e.baseline.as_ref())
    }
    /// What Kyubi last wrote on each point it wrote: the value of the newest command that went
    /// out, when it was read back (`Some`), or `None` while that command's outcome is open or
    /// uncertain (Kyubi may have written something it cannot tell). Rebuilt from the log, so a
    /// restart judges another writer as before.
    pub fn last_written(&self) -> std::collections::HashMap<kyubi_core::ChannelId, Option<i64>> {
        type Newest = (kyubi_core::SeqId, Option<i64>);
        let mut newest: std::collections::HashMap<kyubi_core::ChannelId, Newest> =
            std::collections::HashMap::new();
        for e in self.journal.state.entries.values() {
            if e.request.is_business() || e.started_at.is_none() {
                continue;
            }
            let value = match e.state {
                CommandState::Confirmed | CommandState::Reached | CommandState::NotReached => {
                    Some(e.request.value())
                }
                CommandState::Executing
                | CommandState::AwaitingReadback
                | CommandState::Uncertain => None,
                // Sent and definitely not applied: it changed nothing.
                _ => continue,
            };
            let at = e.latest.seq;
            let slot = newest.entry(e.request.target().id()).or_insert((at, value));
            if at >= slot.0 {
                *slot = (at, value);
            }
        }
        newest.into_iter().map(|(k, (_, v))| (k, v)).collect()
    }
    /// Seal one side record (see [`Self::seal`]) and say where it is in the log: its position
    /// is the sequence a re-seed carries.
    ///
    /// # Errors
    /// As [`Self::seal`].
    pub async fn seal_at(&mut self, record: Record) -> Result<kyubi_core::SeqId, CoordinatorError> {
        self.seal(record).await?;
        self.journal
            .state
            .head
            .map(|h| h.id())
            .ok_or(CoordinatorError::InvalidHistory(
                "append did not reach durable head",
            ))
    }
    /// Returns original immutable intent for runtime guard revalidation.
    pub fn request(&self, id: &CommandId) -> Option<&CommandRequest> {
        self.journal.state.entries.get(id).map(|e| &e.request)
    }
    /// Release timed-out uncertain/readback claims only after sealing one manual-check record.
    /// The retained command identity and Uncertain state still forbid redispatch.
    pub async fn release_uncertain(
        &mut self,
        now: TimestampMs,
        timeout: std::num::NonZeroU64,
        by: ActorId,
    ) -> Result<Vec<Receipt>, CoordinatorError> {
        self.ensure_running()?;
        let due: Vec<_> = self
            .journal
            .state
            .active
            .values()
            .filter_map(|id| {
                let e = self.journal.state.entries.get(id)?;
                crate::ledger::claim_expired(e.state, e.started_at, now, timeout)
                    .then(|| (id.clone(), e.latest.clone()))
            })
            .collect();
        let mut receipts = Vec::new();
        for (id, previous) in due {
            self.execution(
                by.clone(),
                now,
                ExecutionEvent::ManualCheckRequired {
                    id: id.clone(),
                    previous,
                },
            )
            .await?;
            receipts.push(self.receipt(&id, false)?);
        }
        Ok(receipts)
    }
    /// Outstanding claims, including uncertain claims reconstructed on restart.
    pub fn active(&self) -> Vec<(CommandId, CommandState, TimestampMs)> {
        self.journal
            .state
            .active
            .values()
            .filter_map(|id| {
                self.journal.state.entries.get(id).map(|e| {
                    (
                        id.clone(),
                        e.state,
                        e.started_at.unwrap_or(e.request.context().received_at),
                    )
                })
            })
            .collect()
    }
    async fn execution(
        &mut self,
        by: ActorId,
        now: TimestampMs,
        event: ExecutionEvent,
    ) -> Result<(), CoordinatorError> {
        self.commit(
            Record::of(&CommandExecutionRecord::new(by, now, event)?)
                .map_err(|_| CoordinatorError::InvalidHistory("command record does not encode"))?,
        )
        .await
    }
    /// Current durable receipt; lookup never mutates the coordinator.
    pub fn lookup(&self, id: &CommandId) -> Option<Receipt> {
        self.journal
            .state
            .entries
            .get(id)
            .map(|entry| Receipt::of(entry, true))
    }
    /// Returns the owned log so the composition root can close it gracefully.
    pub fn into_store(self) -> L {
        self.journal.into_store()
    }
    fn ensure_running(&self) -> Result<(), CoordinatorError> {
        self.journal.ensure_running()
    }
    fn receipt(&self, id: &CommandId, duplicate: bool) -> Result<Receipt, CoordinatorError> {
        self.journal
            .state
            .entries
            .get(id)
            .map(|e| Receipt::of(e, duplicate))
            .ok_or(CoordinatorError::InvalidHistory(
                "append has no ledger entry",
            ))
    }
    async fn commit(&mut self, record: Record) -> Result<(), CoordinatorError> {
        self.journal.commit(record).await
    }
}

/// An id a business system gave: non-empty, no control characters.
fn plain_id(id: &str) -> bool {
    !id.is_empty() && !id.chars().any(char::is_control)
}
