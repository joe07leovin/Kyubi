//! Writes from the gateway's sealed write log: requests waiting for approval and the last
//! writes with how each ended. Read only: nothing here can request, approve or send a write.
//! Each record touches one entry; waiting requests, remembered targets and last writes are
//! capped (`WriteSettings`), the rest counted.
use kyubi_command_contract::command::CommandAudit;
use kyubi_command_contract::command_execution::{
    CommandExecutionRecord, ExecutionEvent, ExecutionResult,
};
use kyubi_core::Envelope;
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
}

/// The writes read side.
#[derive(Debug, Clone, PartialEq)]
pub struct Writes {
    settings: WriteSettings,
    waiting: BTreeMap<String, Waiting>,
    known: HashMap<String, (String, String, f64)>,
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
        self.last.iter().cloned().collect()
    }

    /// Waiting requests beyond the cap, not kept.
    pub fn not_kept(&self) -> u64 {
        self.not_kept
    }

    fn ended(&mut self, id: &str, outcome: Outcome, at_ms: i64) {
        self.waiting.remove(id);
        self.last.push_front(LastWrite {
            id: id.to_owned(),
            target: self.known.get(id).cloned(),
            outcome,
            at_ms,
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
                if let Some(request) = audit.request() {
                    let target = (
                        request.target().device.to_string(),
                        request.target().address.to_string(),
                        request.number(),
                    );
                    if !self.known.contains_key(&id) {
                        if self.known_order.len() >= self.settings.max_known
                            && let Some(oldest) = self.known_order.pop_front()
                        {
                            self.known.remove(&oldest);
                        }
                        self.known_order.push_back(id.clone());
                    }
                    self.known.insert(id.clone(), target.clone());
                    if self.waiting.len() >= self.settings.max_waiting {
                        self.not_kept += 1;
                        return;
                    }
                    let context = request.context();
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
                        },
                    );
                } else if audit.is_approved() {
                    self.ended(&id, Outcome::Approved, audit.at().get());
                } else {
                    self.ended(&id, Outcome::Rejected, audit.at().get());
                }
            }
        } else if let Some(Ok(execution)) = envelope.open::<CommandExecutionRecord>() {
            {
                let at = execution.at().get();
                match execution.event() {
                    ExecutionEvent::Result { id, outcome, .. } => {
                        let outcome = match outcome {
                            ExecutionResult::Accepted(_) => Outcome::Sent,
                            ExecutionResult::Rejected(_) => Outcome::Refused,
                            ExecutionResult::NotSent => Outcome::NotSent,
                            ExecutionResult::Uncertain => Outcome::Uncertain,
                            ExecutionResult::Created(_) => Outcome::Created,
                        };
                        self.ended(id.as_str(), outcome, at);
                    }
                    ExecutionEvent::Confirmed { id, .. } => {
                        self.ended(id.as_str(), Outcome::Confirmed, at);
                    }
                    ExecutionEvent::ManualCheckRequired { id, .. } => {
                        self.ended(id.as_str(), Outcome::ManualCheck, at);
                    }
                    ExecutionEvent::Cancelled { id, .. } => {
                        self.ended(id.as_str(), Outcome::Cancelled, at);
                    }
                    ExecutionEvent::Found { id, .. } | ExecutionEvent::Reached { id, .. } => {
                        self.ended(id.as_str(), Outcome::Reached, at);
                    }
                    ExecutionEvent::NotReached { id, .. } => {
                        self.ended(id.as_str(), Outcome::NotReached, at);
                    }
                    ExecutionEvent::Attempt { .. }
                    | ExecutionEvent::Sending { .. }
                    | ExecutionEvent::IngressRefused { .. } => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
