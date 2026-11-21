//! The engine core (refactor R1, "like a universal serial bus"): one contract every engine plugs
//! into, and the bus that runs registered engines over the log. An engine says what it reads
//! (`subscribe`), keeps its own state and checkpoint, seals only its own record kinds
//! (`results`), answers questions (`look`), declares its budget (`limits`) and has a life
//! (`start`, `stop`, `health`). Engines are registered at the composition root as data; they
//! never talk to each other except through the bus (records and Look).

use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU64};

use futures_util::StreamExt as _;
use kyubi_core::{Envelope, Kind, LogReplay, LogStore, Record, SeqId};

/// What an engine reads: record kinds by name, or every kind an owner (a crate) owns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subscription {
    /// Kind names (as the kinds table or a named kind spells them).
    pub kinds: BTreeSet<String>,
    /// Owners (crates in the kinds table); every listed kind they own.
    pub owners: BTreeSet<String>,
}

impl Subscription {
    /// Whether a record of `kind` is one this engine reads.
    pub fn wants(&self, kind: &Kind) -> bool {
        let Some(name) = kind.name() else {
            return false;
        };
        self.kinds.contains(name)
            || kyubi_core::kinds::TABLE
                .iter()
                .any(|row| row.1 == name && self.owners.contains(row.2))
    }
}

/// The budget an engine declares, visible to a health guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Resident memory it may hold, in bytes.
    pub memory_bytes: NonZeroU64,
    /// CPU it may use, in milliseconds per second of wall time.
    pub cpu_ms_per_s: NonZeroU32,
}

/// How an engine is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    /// Registered, not started.
    Idle,
    /// Started and taking changes.
    Running,
    /// Running, with a reason a person should know.
    Degraded(String),
    /// Stopped, with the reason.
    Stopped(String),
}

/// Why the bus or an engine refused.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EngineError {
    /// Two engines with one name.
    #[error("an engine named {0} is already registered")]
    Duplicate(String),
    /// No engine with this name.
    #[error("no engine named {0}")]
    Unknown(String),
    /// An engine produced a record of a kind it does not declare as its results.
    #[error("engine {engine} sealed {kind}, which it does not declare as its results")]
    NotItsKind {
        /// The engine.
        engine: String,
        /// The kind it produced.
        kind: String,
    },
    /// The engine's own refusal, in words.
    #[error("engine {engine}: {reason}")]
    Engine {
        /// The engine.
        engine: String,
        /// Its reason.
        reason: String,
    },
    /// The log could not be read or written.
    #[error("log: {0}")]
    Log(String),
}

/// The contract every engine implements.
pub trait Engine: Send {
    /// A stable name (what Look and health name it by).
    fn name(&self) -> &str;
    /// What it reads.
    fn subscribe(&self) -> Subscription;
    /// The record kinds it seals (by name); the bus refuses any other.
    fn results(&self) -> BTreeSet<String>;
    /// Its declared budget.
    fn limits(&self) -> Limits;
    /// Restores its state from its checkpoint (the position its state includes), or from the
    /// start when there is none; the bus then hands it what changed after that position.
    ///
    /// # Errors
    /// The state cannot be rebuilt (its reason in words).
    fn start(&mut self) -> Result<Option<SeqId>, String>;
    /// Takes what changed (only records it subscribes to, in log order) and returns what to
    /// seal (only its own kinds).
    ///
    /// # Errors
    /// Its reason in words; nothing is sealed and its position does not move.
    fn take(&mut self, changes: &[Envelope]) -> Result<Vec<Record>, String>;
    /// Answers a question about its state (the engine API's Look), or `None`.
    fn look(&self, question: &str) -> Option<serde_json::Value>;
    /// How it is.
    fn health(&self) -> Health;
    /// Stops; it keeps nothing the log cannot rebuild.
    fn stop(&mut self);
}

struct Registered {
    engine: Box<dyn Engine>,
    /// The last record of the input it has taken.
    position: Option<SeqId>,
    started: bool,
}

/// What one step did, per engine: records taken and sealed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    /// (engine, records handed to it, records it sealed).
    pub engines: Vec<(String, usize, usize)>,
}

/// The bus: the registered engines and the one way they meet the log.
#[derive(Default)]
pub struct Bus {
    engines: Vec<Registered>,
}

impl std::fmt::Debug for Bus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.engines.iter().map(|r| r.engine.name()))
            .finish()
    }
}

impl Bus {
    /// An empty bus.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an engine (data: the composition root builds the list).
    ///
    /// # Errors
    /// An engine with the same name is already registered.
    pub fn register(&mut self, engine: Box<dyn Engine>) -> Result<(), EngineError> {
        let name = engine.name().to_owned();
        if self.engines.iter().any(|r| r.engine.name() == name) {
            return Err(EngineError::Duplicate(name));
        }
        self.engines.push(Registered {
            engine,
            position: None,
            started: false,
        });
        Ok(())
    }

    /// The registered engines' names and declared limits.
    pub fn limits(&self) -> Vec<(String, Limits)> {
        self.engines
            .iter()
            .map(|r| (r.engine.name().to_owned(), r.engine.limits()))
            .collect()
    }

    /// Hands every engine what changed in `input` since its position (at most `page` records
    /// read per engine), and seals what it returns into `output`. An engine starts (restores its
    /// state) on its first step.
    ///
    /// # Errors
    /// An engine refused, sealed a kind that is not its own, or the log failed; that engine's
    /// position does not move.
    pub async fn step(
        &mut self,
        input: &dyn LogReplay,
        output: &mut dyn LogStore,
        page: usize,
    ) -> Result<Step, EngineError> {
        let mut step = Step::default();
        for registered in &mut self.engines {
            let name = registered.engine.name().to_owned();
            if !registered.started {
                registered.position =
                    registered
                        .engine
                        .start()
                        .map_err(|reason| EngineError::Engine {
                            engine: name.clone(),
                            reason,
                        })?;
                registered.started = true;
            }
            let from = match registered.position {
                None => SeqId::FIRST,
                Some(at) => match at.next() {
                    Ok(next) => next,
                    Err(_) => continue,
                },
            };
            let subscription = registered.engine.subscribe();
            let mut stream = input.replay(from);
            let mut read = 0;
            let mut changes = Vec::new();
            let mut last = registered.position;
            while read < page {
                let Some(envelope) = stream.next().await else {
                    break;
                };
                let envelope = envelope.map_err(|e| EngineError::Log(e.to_string()))?;
                read += 1;
                last = Some(envelope.id());
                if subscription.wants(&envelope.kind()) {
                    changes.push(envelope);
                }
            }
            drop(stream);
            let records = if changes.is_empty() {
                Vec::new()
            } else {
                registered
                    .engine
                    .take(&changes)
                    .map_err(|reason| EngineError::Engine {
                        engine: name.clone(),
                        reason,
                    })?
            };
            let own = registered.engine.results();
            for record in &records {
                let kind = record.kind();
                let named = kind.name().unwrap_or_default().to_owned();
                if !own.contains(&named) {
                    return Err(EngineError::NotItsKind {
                        engine: name,
                        kind: kind.describe(),
                    });
                }
            }
            let sealed = records.len();
            if !records.is_empty() {
                output
                    .append(records)
                    .await
                    .map_err(|e| EngineError::Log(e.to_string()))?;
            }
            registered.position = last;
            step.engines.push((name, changes.len(), sealed));
        }
        Ok(step)
    }

    /// Asks one engine (the engine API's Look goes through here, never engine to engine).
    ///
    /// # Errors
    /// No engine has this name.
    pub fn look(
        &self,
        engine: &str,
        question: &str,
    ) -> Result<Option<serde_json::Value>, EngineError> {
        self.engines
            .iter()
            .find(|r| r.engine.name() == engine)
            .map(|r| r.engine.look(question))
            .ok_or_else(|| EngineError::Unknown(engine.to_owned()))
    }

    /// Every engine's health.
    pub fn health(&self) -> Vec<(String, Health)> {
        self.engines
            .iter()
            .map(|r| (r.engine.name().to_owned(), r.engine.health()))
            .collect()
    }

    /// Stops every engine.
    pub fn stop(&mut self) {
        for registered in &mut self.engines {
            registered.engine.stop();
        }
    }
}

#[cfg(test)]
mod tests;
