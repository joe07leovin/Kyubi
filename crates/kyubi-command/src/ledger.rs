use crate::CoordinatorError;
use kyubi_command_contract::command::CommandObservation;
use kyubi_command_contract::command::{CommandAudit, CommandId, CommandRefusal, CommandRequest};
use kyubi_command_contract::command_execution::{
    CancelReason, CommandExecutionRecord, ExecutionEvent, ExecutionResult,
};
use kyubi_core::{ChainHead, Envelope, LogId, LogKind, QualityClass, Record, RecordRef};
use kyubi_core::{ChannelId, TimestampMs};
use std::collections::HashMap;

/// Records another owner seals in the same Write log as the commands (an approval trust, say):
/// the ledger hands each envelope it does not own to them first, so they replay in log order
/// and are checked again as they are read back. Injected by the composition root.
pub trait SideRecords: Send {
    /// Whether `record` holds against the state now, asked under the coordinator's exclusive
    /// borrow right before it is appended, so nothing can change the state between this check
    /// and the seal. `None` when the record is not one of these.
    fn admits(&self, record: &Record, sealed: &dyn SealedRequests) -> Option<Result<(), String>>;
    /// `None` when the envelope is not one of these records; else whether it holds. A record
    /// that does not hold is the owner's to quarantine (it is sealed and cannot be unsealed);
    /// an error stops the replay and is kept for a log that is not to be believed at all.
    fn take(
        &mut self,
        envelope: &Envelope,
        sealed: &dyn SealedRequests,
    ) -> Option<Result<(), &'static str>>;
}

/// The command requests sealed so far, for a side record that names one.
pub trait SealedRequests {
    /// The sealed request with this id.
    fn request(&self, id: &str) -> Option<&CommandRequest>;
}

struct Sealed<'a>(&'a HashMap<CommandId, Entry>);
impl SealedRequests for Sealed<'_> {
    fn request(&self, id: &str) -> Option<&CommandRequest> {
        let id = CommandId::new(id).ok()?;
        self.0.get(&id).map(|e| &e.request)
    }
}
/// Bounded retained command identities; no automatic eviction or unsafe replay.
#[derive(Debug, Clone, Copy)]
pub struct LedgerLimits {
    max_commands: usize,
}
impl LedgerLimits {
    /// Accepts 1–10,000 retained identities. Capacity exhaustion refuses new
    /// commands; it never evicts an acted-upon identity to make space.
    pub fn new(max_commands: usize) -> Option<Self> {
        (1..=10_000)
            .contains(&max_commands)
            .then_some(Self { max_commands })
    }
    /// Configured maximum retained identities.
    pub fn max_commands(self) -> usize {
        self.max_commands
    }
}
/// Historical request/review state, never permission to execute after replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandState {
    /// Request is durable and awaits independent review.
    Pending,
    /// Approval was sealed; no execution is implied.
    Approved,
    /// Execution intent and target claim are durable.
    Executing,
    /// Server accepted; normal-source confirmation is pending.
    AwaitingReadback,
    /// Outcome is uncertain; the claim may be released only by durable manual-check evidence.
    Uncertain,
    /// Normal-source read-back confirmed the requested value.
    Confirmed,
    /// The native operation was definitely not applied.
    Failed,
    /// Review refused the request.
    Refused(CommandRefusal),
    /// Requested or approved, never sent, and now never will be.
    Cancelled(CancelReason),
    /// Read back, and the paired process value came within tolerance.
    Reached,
    /// Read back, but the paired process value did not come within tolerance in time.
    NotReached,
}
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub(crate) request: CommandRequest,
    pub(crate) root: RecordRef,
    pub(crate) latest: RecordRef,
    pub(crate) state: CommandState,
    pub(crate) observation: Option<CommandObservation>,
    pub(crate) baseline: Option<CommandObservation>,
    pub(crate) started_at: Option<TimestampMs>,
    /// When the read-back confirmed the write.
    pub(crate) confirmed_at: Option<TimestampMs>,
    /// The id a business system gave the record it created.
    pub(crate) created: Option<String>,
}
pub(crate) struct Ledger {
    pub(crate) log: LogId,
    pub(crate) head: Option<ChainHead>,
    pub(crate) entries: HashMap<CommandId, Entry>,
    pub(crate) active: HashMap<ChannelId, CommandId>,
    limits: LedgerLimits,
    side: Option<Box<dyn SideRecords>>,
}
impl Ledger {
    pub(crate) fn new(
        log: LogId,
        limits: LedgerLimits,
        side: Option<Box<dyn SideRecords>>,
    ) -> Result<Self, CoordinatorError> {
        if log.kind != LogKind::Write {
            return Err(CoordinatorError::InvalidHistory(
                "command coordinator requires a Write log",
            ));
        }
        Ok(Self {
            log,
            head: None,
            entries: HashMap::new(),
            active: HashMap::new(),
            limits,
            side,
        })
    }
    /// Whether the side owner takes `record` now (`None`: not a side record, or no owner).
    pub(crate) fn side_admits(&self, record: &Record) -> Option<Result<(), String>> {
        self.side
            .as_ref()
            .and_then(|side| side.admits(record, &Sealed(&self.entries)))
    }
    pub(crate) fn admission(
        &self,
        request: &CommandRequest,
    ) -> Result<Option<&Entry>, CoordinatorError> {
        if let Some(entry) = self.entries.get(request.id()) {
            if !entry.request.same_intent(request) {
                return Err(CoordinatorError::Conflict);
            }
            return Ok(Some(entry));
        }
        if self.entries.len() >= self.limits.max_commands {
            return Err(CoordinatorError::Capacity);
        }
        Ok(None)
    }
    pub(crate) fn apply(&mut self, envelope: &Envelope) -> Result<(), CoordinatorError> {
        let next = crate::journal::next_head(&self.log, self.head, envelope)?;
        let unreadable = || CoordinatorError::InvalidHistory("unreadable command record");
        let sealed = Sealed(&self.entries);
        if let Some(taken) = self
            .side
            .as_mut()
            .and_then(|side| side.take(envelope, &sealed))
        {
            taken.map_err(CoordinatorError::InvalidHistory)?;
            self.head = Some(next);
            return Ok(());
        }
        if let Some(event) = envelope.open::<CommandExecutionRecord>() {
            self.execution(envelope, &event.map_err(|_| unreadable())?)?;
            self.head = Some(next);
            return Ok(());
        }
        let Some(audit) = envelope.open::<CommandAudit>() else {
            return Err(CoordinatorError::InvalidHistory(
                "non-command record in Write log",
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
                    "duplicate requested identity in audit",
                ));
            }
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
                    confirmed_at: None,
                    created: None,
                },
            );
        } else {
            let entry = self
                .entries
                .get_mut(audit.id())
                .ok_or(CoordinatorError::InvalidHistory("outcome has no request"))?;
            if entry.state != CommandState::Pending || audit.request_ref() != Some(&entry.root) {
                return Err(CoordinatorError::InvalidHistory(
                    "invalid command review transition/reference",
                ));
            }
            validate_review(&audit, &entry.request)?;
            entry.state = if audit.is_approved() {
                CommandState::Approved
            } else {
                CommandState::Refused(
                    audit
                        .refusal()
                        .ok_or(CoordinatorError::InvalidHistory("unknown command outcome"))?,
                )
            };
            entry.observation = audit.observation().cloned();
            entry.latest = at;
        }
        self.head = Some(next);
        Ok(())
    }
    fn execution(
        &mut self,
        envelope: &Envelope,
        audit: &CommandExecutionRecord,
    ) -> Result<(), CoordinatorError> {
        let at = RecordRef {
            log: self.log.clone(),
            seq: envelope.id(),
        };
        let (id, previous) = match audit.event() {
            ExecutionEvent::Attempt { id, approval, .. }
            | ExecutionEvent::Sending { id, approval } => (id, approval),
            ExecutionEvent::Found { id, previous, .. } => (id, previous),
            ExecutionEvent::ManualCheckRequired { id, previous }
            | ExecutionEvent::Cancelled { id, previous, .. }
            | ExecutionEvent::Reached { id, previous, .. }
            | ExecutionEvent::NotReached { id, previous }
            | ExecutionEvent::Result { id, previous, .. }
            | ExecutionEvent::Confirmed { id, previous, .. }
            | ExecutionEvent::ConfirmedWithin { id, previous, .. } => (id, previous),
            ExecutionEvent::IngressRefused { .. } => return Ok(()),
        };
        let entry = self
            .entries
            .get_mut(id)
            .ok_or(CoordinatorError::InvalidHistory("execution has no request"))?;
        if &entry.latest != previous {
            return Err(CoordinatorError::InvalidHistory(
                "execution predecessor mismatch",
            ));
        }
        let channel = entry.request.target().id();
        match audit.event() {
            ExecutionEvent::Cancelled { reason, .. } => {
                if !matches!(entry.state, CommandState::Pending | CommandState::Approved)
                    || self.active.get(&channel) == Some(id)
                {
                    return Err(CoordinatorError::InvalidHistory(
                        "only an unsent command can be cancelled",
                    ));
                }
                entry.state = CommandState::Cancelled(*reason);
            }
            ExecutionEvent::ManualCheckRequired { .. } => {
                if !matches!(
                    entry.state,
                    CommandState::Executing
                        | CommandState::AwaitingReadback
                        | CommandState::Uncertain
                ) || self.active.get(&channel) != Some(id)
                    || entry.started_at.is_none_or(|at| audit.at() < at)
                {
                    return Err(CoordinatorError::InvalidHistory(
                        "invalid uncertain target release",
                    ));
                }
                entry.state = CommandState::Uncertain;
                self.active.remove(&channel);
            }
            ExecutionEvent::Attempt { baseline, .. } => {
                if entry.state != CommandState::Approved
                    || self.active.contains_key(&channel)
                    || baseline.channel != channel
                    || baseline.record.log.edge != self.log.edge
                    || baseline.at > audit.at()
                {
                    return Err(CoordinatorError::InvalidHistory("invalid target claim"));
                }
                entry.state = CommandState::Executing;
                entry.baseline = Some(baseline.clone());
                entry.started_at = Some(audit.at());
                self.active.insert(channel, id.clone());
            }
            ExecutionEvent::Result { outcome, .. } => {
                if !matches!(
                    entry.state,
                    CommandState::Executing | CommandState::AwaitingReadback
                ) || (entry.state == CommandState::AwaitingReadback
                    && *outcome != ExecutionResult::Uncertain)
                    || self.active.get(&channel) != Some(id)
                {
                    return Err(CoordinatorError::InvalidHistory("invalid execution result"));
                }
                entry.state = match outcome {
                    // A business system created the record and named it: written. The
                    // target is free; the id is read back next (Found).
                    ExecutionResult::Created(external) => {
                        if !entry.request.is_business() {
                            return Err(CoordinatorError::InvalidHistory(
                                "only a business write creates a record",
                            ));
                        }
                        entry.created = Some(external.clone());
                        entry.confirmed_at = Some(audit.at());
                        self.active.remove(&channel);
                        CommandState::Confirmed
                    }
                    ExecutionResult::Accepted(_) => CommandState::AwaitingReadback,
                    ExecutionResult::Uncertain => CommandState::Uncertain,
                    ExecutionResult::Rejected(_) | ExecutionResult::NotSent => {
                        self.active.remove(&channel);
                        CommandState::Failed
                    }
                };
            }
            ExecutionEvent::Sending { .. } => {
                if entry.state != CommandState::Approved
                    || !entry.request.is_business()
                    || self.active.contains_key(&channel)
                {
                    return Err(CoordinatorError::InvalidHistory("invalid business send"));
                }
                entry.state = CommandState::Executing;
                entry.started_at = Some(audit.at());
                self.active.insert(channel, id.clone());
            }
            ExecutionEvent::Found {
                record,
                external_id,
                ..
            } => {
                if entry.state != CommandState::Confirmed
                    || entry.created.as_deref() != Some(external_id.as_str())
                    || record.log.edge != self.log.edge
                {
                    return Err(CoordinatorError::InvalidHistory(
                        "invalid business read-back",
                    ));
                }
                entry.state = CommandState::Reached;
            }
            ExecutionEvent::Confirmed { observation, .. }
            | ExecutionEvent::ConfirmedWithin { observation, .. } => {
                // Exactly the value, or within the tolerance sealed with the confirmation.
                let tolerance = match audit.event() {
                    ExecutionEvent::ConfirmedWithin { tolerance, .. } => f64::from_bits(*tolerance),
                    _ => 0.0,
                };
                let encoding = entry.request.target().encoding;
                let matches = observation.value == entry.request.value()
                    || kyubi_command_contract::command::value::within(
                        encoding,
                        observation.value,
                        entry.request.value(),
                        tolerance,
                    );
                let base = entry
                    .baseline
                    .as_ref()
                    .ok_or(CoordinatorError::InvalidHistory(
                        "missing execution baseline",
                    ))?;
                if !matches!(
                    entry.state,
                    // Reconciliation after reopen can directly follow an orphan
                    // intent. Replay sees Executing until recovery normalization.
                    // Live confirm still requires AwaitingReadback or Uncertain.
                    CommandState::Executing
                        | CommandState::AwaitingReadback
                        | CommandState::Uncertain
                ) || self.active.get(&channel) != Some(id)
                    || observation.channel != channel
                    || observation.record.log != base.record.log
                    || observation.record.seq <= base.record.seq
                    || !matches
                    || Some(observation.at) < entry.started_at
                {
                    return Err(CoordinatorError::InvalidHistory(
                        "invalid command confirmation",
                    ));
                }
                entry.state = CommandState::Confirmed;
                entry.confirmed_at = Some(audit.at());
                self.active.remove(&channel);
            }
            ExecutionEvent::Reached { observation, .. } => {
                if entry.state != CommandState::Confirmed
                    || observation.record.log.edge != self.log.edge
                    || entry.started_at.is_none_or(|at| observation.at < at)
                {
                    return Err(CoordinatorError::InvalidHistory("invalid reached record"));
                }
                entry.state = CommandState::Reached;
            }
            ExecutionEvent::NotReached { .. } => {
                if entry.state != CommandState::Confirmed {
                    return Err(CoordinatorError::InvalidHistory(
                        "invalid not-reached record",
                    ));
                }
                entry.state = CommandState::NotReached;
            }
            ExecutionEvent::IngressRefused { .. } => {}
        }
        entry.latest = at;
        Ok(())
    }
}
fn validate_review(audit: &CommandAudit, request: &CommandRequest) -> Result<(), CoordinatorError> {
    if audit.is_approved() {
        // A device approval names the reading it was judged on; a business approval has none.
        let evidence_ok = match (audit.observation(), request.is_business()) {
            (Some(observation), false) => {
                observation.channel == request.target().id()
                    && observation.quality == Some(QualityClass::Good)
            }
            (None, true) => true,
            _ => false,
        };
        if audit.actor() == &request.context().by
            || audit.policy_digest() != Some(request.context().policy)
            || audit.at() < request.context().received_at
            || audit.at() < request.context().issued_at
            || audit.at() >= request.context().expires_at
            || !evidence_ok
        {
            return Err(CoordinatorError::InvalidHistory(
                "approval contradicts requested identity/policy/evidence",
            ));
        }
    }
    Ok(())
}

impl crate::journal::Projection for Ledger {
    fn head(&self) -> Option<ChainHead> {
        self.head
    }
    fn apply(&mut self, envelope: &Envelope) -> Result<(), CoordinatorError> {
        Ledger::apply(self, envelope)
    }
}

// One timeout policy for device and business claims, anchored to durable intent.
pub(crate) fn claim_expired(
    state: CommandState,
    started: Option<TimestampMs>,
    now: TimestampMs,
    timeout: std::num::NonZeroU64,
) -> bool {
    matches!(
        state,
        CommandState::Uncertain | CommandState::AwaitingReadback
    ) && started
        .is_some_and(|at| i128::from(now.get()) - i128::from(at.get()) >= i128::from(timeout.get()))
}
