//! Writes from the gateway's sealed write log: requests waiting for approval and the last
//! writes with how each ended. Read only: nothing here can request, approve or send a write.
//! Each record touches one entry; waiting requests, remembered targets and last writes are
//! capped (`WriteSettings`), the rest counted.
use kyubi_command_contract::command::{CommandAudit, CommandObservation};
use kyubi_command_contract::command_execution::{
    CommandExecutionRecord, CommandState, ExecutionEvent, ExecutionResult,
};
use kyubi_core::{Envelope, PayloadEncoding, SeqId};
use kyubi_profiler::read::Feed;
use std::collections::{BTreeMap, HashMap, VecDeque};

/// Bounds of the writes read side (screens settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteSettings {
    /// Requests kept while they wait; more are counted.
    pub max_waiting: usize,
    /// Last writes kept, newest first.
    pub last_writes: usize,
    /// Requests whose target is remembered for the writes that follow them.
    pub max_known: usize,
}

/// A request waiting for approval.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    /// The request's id.
    pub id: String,
    /// Source and address it would write.
    pub source: String,
    /// The point's address.
    pub address: String,
    /// The value asked for.
    pub value: f64,
    /// Who asked.
    pub by: String,
    /// When the gateway received it.
    pub at_ms: i64,
    /// When it stops being valid.
    pub expires_ms: i64,
    /// Why, in the asker's words.
    pub reason: String,
    /// A business request's fields, name and value as text; empty for a device write.
    pub fields: Vec<(String, String)>,
    /// The request exactly as sealed: what an approver's signature is over (its digest is
    /// computed from these facts, never from what a screen shows).
    pub sealed: Box<kyubi_command_contract::command::CommandRequest>,
}

/// A business request's fields as name and text, in the order sealed.
fn fields(parameters: &[u8]) -> Vec<(String, String)> {
    match serde_json::from_slice::<serde_json::Value>(parameters) {
        Ok(serde_json::Value::Object(map)) => map
            .into_iter()
            .map(|(name, value)| {
                let text = match value {
                    serde_json::Value::String(s) => s,
                    other => other.to_string(),
                };
                (name, text)
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// How a write ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Refused at review.
    Rejected,
    /// Sent and accepted by the device.
    Sent,
    /// The device refused it.
    Refused,
    /// Not sent.
    NotSent,
    /// Sent, result unknown.
    Uncertain,
    /// Read back and confirmed.
    Confirmed,
    /// A person must check the device.
    ManualCheck,
    /// Approved; waits to be sent when the point is free.
    Approved,
    /// Never sent, and never will be.
    Cancelled,
    /// A business system created the record (its id still to be read back).
    Created,
    /// Written, and the process value followed (or, for a business record, its id was read back).
    Reached,
    /// Written, but the process value did not follow in time.
    NotReached,
}

/// One write and how it ended.
#[derive(Debug, Clone, PartialEq)]
pub struct LastWrite {
    /// The request's id.
    pub id: String,
    /// Source, address and value, when the request is remembered.
    pub target: Option<(String, String, f64)>,
    /// How it ended.
    pub outcome: Outcome,
    /// When.
    pub at_ms: i64,
    /// Sequence of this event in the sealed write log.
    pub sequence: SeqId,
    /// Evidence held within the configured remembered-request budget.
    pub receipt: Receipt,
}

/// Evidence associated with a write, retained alongside its bounded history.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Receipt {
    /// Target encoding, needed to interpret the sealed numeric observations.
    pub encoding: Option<PayloadEncoding>,
    /// When, by whom, expiry and write-log sequence of the original request.
    pub requested: Option<(i64, String, i64, SeqId)>,
    /// When, by whom and write-log sequence of the approval.
    pub approved: Option<(i64, String, SeqId)>,
    /// When and write-log sequence of the attempt, with its independent baseline if present.
    pub attempted: Option<(i64, SeqId, Option<CommandObservation>)>,
    /// The independent reading used to confirm the write.
    pub readback: Option<CommandObservation>,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Known {
    target: Option<(String, String, f64)>,
    receipt: Receipt,
}

/// The writes read side.
#[derive(Debug, Clone, PartialEq)]
pub struct Writes {
    settings: WriteSettings,
    waiting: BTreeMap<String, Waiting>,
    /// Commands still open by the command contract's one rule, with their sealed expiry (as
    /// many as are kept waiting).
    open: HashMap<String, (CommandState, i64)>,
    /// The latest sealed time read from a command record: a command past its expiry is not open.
    clock_ms: i64,
    /// The latest expiry of an open command not kept for the cap: until then an unknown command
    /// counts as open, never as closed.
    unkept_until_ms: Option<i64>,
    known: HashMap<String, Known>,
    known_order: VecDeque<String>,
    last: VecDeque<LastWrite>,
    not_kept: u64,
}

impl Writes {
    /// An empty read side.
    pub fn new(settings: WriteSettings) -> Self {
        Self {
            settings,
            waiting: BTreeMap::new(),
            open: HashMap::new(),
            clock_ms: i64::MIN,
            unkept_until_ms: None,
            known: HashMap::new(),
            known_order: VecDeque::new(),
            last: VecDeque::new(),
            not_kept: 0,
        }
    }

    /// Requests waiting for approval at `now_ms` (expired ones are not waiting), oldest first.
    pub fn waiting(&self, now_ms: i64) -> Vec<Waiting> {
        let mut waiting: Vec<_> = self
            .waiting
            .values()
            .filter(|w| w.expires_ms > now_ms)
            .cloned()
            .collect();
        waiting.sort_by_key(|w| w.at_ms);
        waiting
    }

    /// The last writes, newest first.
    pub fn last(&self) -> Vec<LastWrite> {
        self.last
            .iter()
            .cloned()
            .map(|mut write| {
                if let Some(known) = self.known.get(&write.id) {
                    write.receipt = known.receipt.clone();
                }
                write
            })
            .collect()
    }

    /// Whether the request with this id is kept as waiting for its review (expired or not).
    pub fn is_waiting(&self, id: &str) -> bool {
        self.waiting.contains_key(id)
    }

    /// Whether the command with this id is still open, by the command contract's rule
    /// ([`CommandState::is_open`]), the same the gateway's ledger keeps: waiting for its
    /// review, or approved and waiting for its send, and not past its sealed expiry (the
    /// gateway sends nothing past it). While an open command is not kept for the cap, a command
    /// not kept counts as open: the cap never makes an open command look closed.
    pub fn is_open(&self, id: &str) -> bool {
        match self.open.get(id) {
            Some((state, expires_ms)) => state.is_open() && *expires_ms > self.clock_ms,
            None => self.unkept_until_ms.is_some_and(|u| u > self.clock_ms),
        }
    }

    /// The command with this id moved to `state`; kept only while it is open.
    fn moved(&mut self, id: &str, state: CommandState) {
        if state.is_open() {
            if let Some((kept, _)) = self.open.get_mut(id) {
                *kept = state;
            }
        } else {
            self.open.remove(id);
        }
    }

    /// A command was requested, open until `expires_ms`. At the cap, the expired ones go first;
    /// when none has expired it is not kept and is counted open until its expiry.
    fn opened(&mut self, id: &str, expires_ms: i64) {
        if !self.open.contains_key(id) && self.open.len() >= self.settings.max_waiting {
            let clock = self.clock_ms;
            self.open.retain(|_, (_, expires)| *expires > clock);
        }
        if self.open.contains_key(id) || self.open.len() < self.settings.max_waiting {
            self.open
                .insert(id.to_owned(), (CommandState::Pending, expires_ms));
        } else {
            self.unkept_until_ms = Some(
                self.unkept_until_ms
                    .map_or(expires_ms, |u| u.max(expires_ms)),
            );
        }
    }

    /// Waiting requests beyond the cap, not kept.
    pub fn not_kept(&self) -> u64 {
        self.not_kept
    }

    fn remember(&mut self, id: &str) -> Option<&mut Known> {
        if self.settings.max_known == 0 {
            return None;
        }
        if !self.known.contains_key(id) {
            if self.known_order.len() >= self.settings.max_known
                && let Some(oldest) = self.known_order.pop_front()
            {
                self.known.remove(&oldest);
            }
            self.known_order.push_back(id.to_owned());
        }
        Some(self.known.entry(id.to_owned()).or_default())
    }

    fn ended(&mut self, id: &str, outcome: Outcome, at_ms: i64, sequence: SeqId) {
        self.waiting.remove(id);
        let known = self.known.get(id).cloned().unwrap_or_default();
        self.last.push_front(LastWrite {
            id: id.to_owned(),
            target: known.target,
            outcome,
            at_ms,
            sequence,
            receipt: known.receipt,
        });
        self.last.truncate(self.settings.last_writes);
    }
}

impl Feed for Writes {
    fn feed(&mut self, envelope: &Envelope) {
        // Command records are opened by their owner, the command contract.
        if let Some(Ok(audit)) = envelope.open::<CommandAudit>() {
            {
                let id = audit.id().as_str().to_owned();
                self.clock_ms = self.clock_ms.max(audit.at().get());
                if let Some(request) = audit.request() {
                    let target = (
                        request.target().device.to_string(),
                        request.target().address.to_string(),
                        request.number(),
                    );
                    let context = request.context();
                    if let Some(known) = self.remember(&id) {
                        known.target = Some(target.clone());
                        known.receipt.encoding = Some(request.target().encoding);
                        known.receipt.requested = Some((
                            context.received_at.get(),
                            context.by.to_string(),
                            context.expires_at.get(),
                            envelope.id(),
                        ));
                    }
                    self.opened(&id, context.expires_at.get());
                    if self.waiting.len() >= self.settings.max_waiting {
                        self.not_kept += 1;
                        return;
                    }
                    self.waiting.insert(
                        id.clone(),
                        Waiting {
                            id,
                            source: target.0,
                            address: target.1,
                            value: target.2,
                            by: context.by.to_string(),
                            at_ms: context.received_at.get(),
                            expires_ms: context.expires_at.get(),
                            reason: context.reason.clone(),
                            fields: fields(request.parameters()),
                            sealed: Box::new(request.clone()),
                        },
                    );
                } else if audit.is_approved() {
                    if let Some(known) = self.remember(&id) {
                        known.receipt.approved =
                            Some((audit.at().get(), audit.actor().to_string(), envelope.id()));
                    }
                    self.moved(&id, CommandState::Approved);
                    self.ended(&id, Outcome::Approved, audit.at().get(), envelope.id());
                } else {
                    if let Some(refusal) = audit.refusal() {
                        self.moved(&id, CommandState::Refused(refusal));
                    }
                    self.ended(&id, Outcome::Rejected, audit.at().get(), envelope.id());
                }
            }
        } else if let Some(Ok(execution)) = envelope.open::<CommandExecutionRecord>() {
            {
                let at = execution.at().get();
                self.clock_ms = self.clock_ms.max(at);
                let sequence = envelope.id();
                if let Some((id, state)) = state_after(execution.event()) {
                    self.moved(id.as_str(), state);
                }
                match execution.event() {
                    ExecutionEvent::Result { id, outcome, .. } => {
                        let outcome = match outcome {
                            ExecutionResult::Accepted(_) => Outcome::Sent,
                            ExecutionResult::Rejected(_) => Outcome::Refused,
                            ExecutionResult::NotSent => Outcome::NotSent,
                            ExecutionResult::Uncertain => Outcome::Uncertain,
                            ExecutionResult::Created(_) => Outcome::Created,
                        };
                        self.ended(id.as_str(), outcome, at, sequence);
                    }
                    ExecutionEvent::Confirmed {
                        id, observation, ..
                    }
                    | ExecutionEvent::ConfirmedWithin {
                        id, observation, ..
                    } => {
                        if let Some(known) = self.remember(id.as_str()) {
                            known.receipt.readback = Some(observation.clone());
                        }
                        self.ended(id.as_str(), Outcome::Confirmed, at, sequence);
                    }
                    ExecutionEvent::ManualCheckRequired { id, .. } => {
                        self.ended(id.as_str(), Outcome::ManualCheck, at, sequence);
                    }
                    ExecutionEvent::Cancelled { id, .. } => {
                        self.ended(id.as_str(), Outcome::Cancelled, at, sequence);
                    }
                    ExecutionEvent::Found { id, .. } | ExecutionEvent::Reached { id, .. } => {
                        self.ended(id.as_str(), Outcome::Reached, at, sequence);
                    }
                    ExecutionEvent::NotReached { id, .. } => {
                        self.ended(id.as_str(), Outcome::NotReached, at, sequence);
                    }
                    ExecutionEvent::Attempt { id, baseline, .. } => {
                        if let Some(known) = self.remember(id.as_str()) {
                            known.receipt.attempted = Some((at, sequence, Some(baseline.clone())));
                        }
                    }
                    ExecutionEvent::Sending { id, .. } => {
                        if let Some(known) = self.remember(id.as_str()) {
                            known.receipt.attempted = Some((at, sequence, None));
                        }
                    }
                    ExecutionEvent::IngressRefused { .. } => {}
                }
            }
        }
    }
}

/// The state an execution record leaves its command in, as far as whether it is still open
/// goes: sending started, cancelled, or ended (`None`: no command named).
fn state_after(
    event: &ExecutionEvent,
) -> Option<(&kyubi_command_contract::command::CommandId, CommandState)> {
    Some(match event {
        ExecutionEvent::Attempt { id, .. } | ExecutionEvent::Sending { id, .. } => {
            (id, CommandState::Executing)
        }
        ExecutionEvent::Cancelled { id, reason, .. } => (id, CommandState::Cancelled(*reason)),
        ExecutionEvent::Result { id, outcome, .. } => (
            id,
            match outcome {
                ExecutionResult::Accepted(_) => CommandState::AwaitingReadback,
                ExecutionResult::Uncertain => CommandState::Uncertain,
                ExecutionResult::Rejected(_) | ExecutionResult::NotSent => CommandState::Failed,
                ExecutionResult::Created(_) => CommandState::Confirmed,
            },
        ),
        ExecutionEvent::ManualCheckRequired { id, .. } => (id, CommandState::Uncertain),
        ExecutionEvent::Confirmed { id, .. } | ExecutionEvent::ConfirmedWithin { id, .. } => {
            (id, CommandState::Confirmed)
        }
        ExecutionEvent::Found { id, .. } | ExecutionEvent::Reached { id, .. } => {
            (id, CommandState::Reached)
        }
        ExecutionEvent::NotReached { id, .. } => (id, CommandState::NotReached),
        ExecutionEvent::IngressRefused { .. } => return None,
    })
}

#[cfg(test)]
mod tests;
