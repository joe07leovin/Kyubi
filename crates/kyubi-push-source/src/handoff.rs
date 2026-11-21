//! Sealed-through handoff shared by every push source, whatever carries the input
//! (an HTTP request, a broker message). Events wait here in arrival order; a Read offers
//! them under one position token, and each input's release runs once, only after the
//! host reports every reading it produced sealed. Close or stop cancels, never confirms.
use kyubi_adapter_contract::{
    adapter_source::{SourceFailure, SourceResult, WireEvent},
    operations::LinkState,
};
use kyubi_source_process::server::{EventsBudget, RequestContext};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
/// Runs once per admitted input: `true` after every reading it produced is sealed,
/// `false` when intake closes first.
pub type Release = Box<dyn FnOnce(bool) + Send>;
struct Ticket {
    remaining: usize,
    release: Option<Release>,
}
struct Entry {
    event: WireEvent,
    ticket: Option<Arc<Mutex<Ticket>>>,
    bytes: usize,
}
/// Why an input was not admitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Intake stopped or closed.
    Stopped,
    /// Pending plus offered events or bytes would pass the package's bound.
    Full,
}
/// Package bounds for waiting events.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    /// Most pending plus offered events.
    pub events: usize,
    /// Most pending plus offered reading payload bytes.
    pub bytes: usize,
}
/// Ordered, bounded events waiting for the host's sealed-through receipt.
#[derive(Default)]
pub struct Handoff {
    pending: VecDeque<Entry>,
    offered: Vec<Entry>,
    bytes: usize,
    loss: Option<u8>,
    last_delivery: Option<Instant>,
    silence_reported: bool,
    accepting: bool,
    /// Token of the offered batch the host has not yet reported sealed.
    offered_token: Option<u64>,
    /// Last token handed out, continuing from the sealed one the host resumes with.
    last_token: u64,
}
impl Handoff {
    /// Accepting handoff continuing after the host's last sealed token.
    pub fn open(last_token: u64) -> Self {
        Self {
            accepting: true,
            last_token,
            ..Default::default()
        }
    }
    /// Whether new input is admitted.
    pub fn accepting(&self) -> bool {
        self.accepting
    }
    /// Stop admitting new input; waiting events are still offered.
    pub fn stop(&mut self) {
        self.accepting = false;
    }
    /// Report one source-wide loss before the next offered events; the first cause wins
    /// until it is offered.
    pub fn loss(&mut self, cause: kyubi_core::GapCause) {
        self.loss.get_or_insert(cause.code());
    }
    /// Silence is reported and nothing has been delivered since.
    pub fn silent(&self) -> bool {
        self.silence_reported
    }
    /// Time of the last offered reading.
    pub fn last_delivery(&self) -> Option<Instant> {
        self.last_delivery
    }
    /// Events admitted and not yet offered.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }
    /// Nothing pending, offered or waiting for a seal.
    pub fn drained(&self) -> bool {
        self.pending.is_empty() && self.offered.is_empty() && self.loss.is_none()
    }
    /// Whether these events fit the bounds now; a source that can wait (stop reading
    /// its transport) checks first and so slows the far side instead of losing input.
    pub fn fits(&self, events: &[WireEvent], bounds: Bounds) -> bool {
        let bytes = events
            .iter()
            .map(|e| match e {
                WireEvent::Reading { sample, .. } => sample.payload.len(),
                _ => 0,
            })
            .sum::<usize>();
        self.pending
            .len()
            .saturating_add(self.offered.len())
            .saturating_add(events.len())
            <= bounds.events
            && self.bytes.saturating_add(bytes) <= bounds.bytes
    }
    /// Admit one input's events in order. `release` runs after all its readings seal,
    /// at once when it produced none.
    /// # Errors
    /// Intake stopped, or the bound would be passed; nothing is admitted then and
    /// `release` is returned to the caller unrun.
    pub fn admit(
        &mut self,
        events: Vec<WireEvent>,
        release: Option<Release>,
        bounds: Bounds,
    ) -> Result<(), (Refusal, Option<Release>)> {
        if !self.accepting {
            return Err((Refusal::Stopped, release));
        }
        let size = |e: &WireEvent| match e {
            WireEvent::Reading { sample, .. } => sample.payload.len(),
            _ => 0,
        };
        let bytes = events.iter().map(size).sum::<usize>();
        if self
            .pending
            .len()
            .saturating_add(self.offered.len())
            .saturating_add(events.len())
            > bounds.events
            || self.bytes.saturating_add(bytes) > bounds.bytes
        {
            return Err((Refusal::Full, release));
        }
        let readings = events
            .iter()
            .filter(|e| matches!(e, WireEvent::Reading { .. }))
            .count();
        let ticket = match (readings, release) {
            (0, Some(release)) => {
                release(true);
                None
            }
            (0, None) | (_, None) => None,
            (remaining, Some(release)) => Some(Arc::new(Mutex::new(Ticket {
                remaining,
                release: Some(release),
            }))),
        };
        self.bytes += bytes;
        for event in events {
            let bytes = size(&event);
            let ticket = matches!(event, WireEvent::Reading { .. })
                .then(|| ticket.clone())
                .flatten();
            self.pending.push_back(Entry {
                event,
                ticket,
                bytes,
            });
        }
        Ok(())
    }
    /// Offer waiting events under a new position token. `silence_after` reports one
    /// silence loss when nothing was delivered for that long.
    /// # Errors
    /// A previous offer is not yet sealed, or one event does not fit the reply.
    pub fn read(
        &mut self,
        limit: usize,
        ctx: RequestContext,
        stopped: bool,
        silence_after: Option<Duration>,
        link: LinkState,
    ) -> Result<SourceResult, SourceFailure> {
        if limit == 0 || self.offered_token.is_some() {
            // The host reports a seal before the next Read; never confirm without one.
            return Err(SourceFailure::Configuration);
        }
        let silent = !stopped
            && self.pending.is_empty()
            && !self.silence_reported
            && silence_after
                .is_some_and(|after| self.last_delivery.is_some_and(|at| at.elapsed() > after));
        let mut budget = EventsBudget::new(ctx)?;
        let mut events = Vec::new();
        if self.loss.is_some() || silent {
            let event = WireEvent::Loss {
                cause: if silent {
                    kyubi_core::GapCause::Silence.code()
                } else {
                    self.loss
                        .unwrap_or(kyubi_core::GapCause::Disconnected.code())
                },
            };
            if !budget.admit(&event) {
                return Err(SourceFailure::Budget);
            }
            events.push(event);
            self.loss = None;
            self.silence_reported |= silent;
        }
        while events.len() < limit {
            let Some(front) = self.pending.front() else {
                break;
            };
            if !budget.admit(&front.event) {
                if events.is_empty() {
                    return Err(SourceFailure::Budget);
                }
                break;
            }
            if let Some(entry) = self.pending.pop_front() {
                if matches!(entry.event, WireEvent::Reading { .. }) {
                    self.last_delivery = Some(Instant::now());
                    self.silence_reported = false;
                }
                events.push(entry.event.clone());
                self.offered.push(entry);
            }
        }
        let finished = stopped && events.is_empty() && self.drained();
        let batch = SourceResult::Events {
            link: if self.silence_reported {
                LinkState::Down
            } else {
                link
            },
            finished,
            events,
            issue: None,
        };
        if matches!(&batch, SourceResult::Events { events, .. } if events.is_empty()) {
            return Ok(batch);
        }
        let token = self
            .last_token
            .checked_add(1)
            .ok_or(SourceFailure::Budget)?;
        self.last_token = token;
        self.offered_token = Some(token);
        Ok(SourceResult::Positioned {
            batch: Box::new(batch),
            token: token.to_string(),
        })
    }
    /// The host sealed the offered batch: release every input it completes.
    /// # Errors
    /// The token is not the one offered.
    pub fn sealed(&mut self, token: &str) -> Result<(), SourceFailure> {
        if self.offered_token.map(|t| t.to_string()).as_deref() != Some(token) {
            return Err(SourceFailure::Configuration);
        }
        self.offered_token = None;
        for entry in self.offered.drain(..) {
            self.bytes = self.bytes.saturating_sub(entry.bytes);
            let Some(ticket) = entry.ticket else {
                continue;
            };
            if let Ok(mut ticket) = ticket.lock() {
                ticket.remaining -= 1;
                if ticket.remaining == 0
                    && let Some(release) = ticket.release.take()
                {
                    release(true);
                }
            }
        }
        Ok(())
    }
    /// Stop intake and cancel every waiting input; none is confirmed.
    pub fn close(&mut self) {
        self.accepting = false;
        for entry in self.pending.iter().chain(self.offered.iter()) {
            if let Some(ticket) = &entry.ticket
                && let Ok(mut ticket) = ticket.lock()
                && let Some(release) = ticket.release.take()
            {
                release(false);
            }
        }
        self.pending.clear();
        self.offered.clear();
        self.bytes = 0;
    }
}
