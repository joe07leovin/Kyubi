//! The engine core (refactor R1, "like a universal serial bus"): one contract every engine plugs
//! into, and the bus that runs registered engines over the logs. An engine says what it reads
//! (`subscribe`: logs, and kinds or owners), rebuilds its own state from the log (`start`),
//! advances on time (`step`), seals only its own record kinds (the bus's sealing port refuses
//! any other), answers questions (`look`), declares its budget (`limits`) and has a life
//! (`start`, `stop`, `health`). Engines are registered at the composition root as data; they
//! never talk to each other except through the bus (records and Look).

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use kyubi_core::{
    BoxStream, ChainHead, Envelope, Kind, LogId, LogKind, LogReplay, LogStore, LogStoreError,
    Record, RowReader, SeqId, TimestampMs,
};

/// An engine's future. Not `Send`: an engine's bus runs on its own thread (as the rules host
/// did), so an engine may hold its logs across an await.
pub type EngineFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + 'a>>;

/// The logs the bus can read, by log; an engine sees only the ones it subscribes to.
pub type Logs = BTreeMap<LogId, Arc<dyn RowReader>>;

/// What an engine reads: which logs, and in them which record kinds (by name or by owner).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subscription {
    /// The kinds of log it reads.
    pub logs: BTreeSet<LogKind>,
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

/// A connection pool an engine holds, with its most open at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pool {
    /// What it connects to, in words.
    pub name: String,
    /// The most connections open at once.
    pub max: NonZeroU32,
}

/// The budget an engine declares, visible to a health guard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Resident memory it may hold, in bytes.
    pub memory_bytes: NonZeroU64,
    /// CPU it may use, in milliseconds per second of wall time.
    pub cpu_ms_per_s: NonZeroU32,
    /// The connection pools it holds (none for an engine that only reads the bus's logs).
    pub pools: Vec<Pool>,
}

/// How an engine is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    /// Registered, not started.
    Idle,
    /// Started and stepping.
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
    /// The engine's own refusal, in words.
    #[error("engine {engine}: {reason}")]
    Engine {
        /// The engine.
        engine: String,
        /// Its reason.
        reason: String,
    },
}

/// The contract every engine implements.
pub trait Engine: Send {
    /// A stable name (what Look and health name it by).
    fn name(&self) -> &str;
    /// What it reads.
    fn subscribe(&self) -> Subscription;
    /// The record kinds it seals (by name); the bus's sealing port refuses any other.
    fn results(&self) -> BTreeSet<String>;
    /// Its declared budget.
    fn limits(&self) -> Limits;
    /// Rebuilds its state from its checkpoint and the logs, before its first step.
    fn start<'a>(
        &'a mut self,
        logs: &'a Logs,
        out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<(), String>>;
    /// Advances to wall time `now`: reads what changed in its logs since its position, seals
    /// its results through `out`; returns how many records it sealed.
    fn step<'a>(
        &'a mut self,
        now: TimestampMs,
        logs: &'a Logs,
        out: &'a mut dyn LogStore,
    ) -> EngineFuture<'a, Result<usize, String>>;
    /// Answers a question about its state (the engine API's Look), or `None`.
    fn look(&self, question: &str) -> Option<serde_json::Value>;
    /// How it is.
    fn health(&self) -> Health;
    /// The bytes of state it holds now (what may grow), compared with its declared budget.
    fn held_bytes(&self) -> u64;
    /// Its last work before the bus stops it: seal what it still owes. The bus calls it once,
    /// after its last step and before its log closes.
    fn finish<'a>(&'a mut self, out: &'a mut dyn LogStore) -> EngineFuture<'a, Result<(), String>> {
        let _ = out;
        Box::pin(async { Ok(()) })
    }
}

/// An engine's own log, as the composition root hands it to the bus (it closes it at the end).
pub trait EngineLog: LogStore + Send {
    /// Closes the log after the last step.
    fn close(self: Box<Self>) -> EngineFuture<'static, Result<(), String>>;
}

/// The bus's sealing port for one engine: its log, refusing every kind it does not own.
struct Guard<'a> {
    engine: &'a str,
    kinds: &'a BTreeSet<String>,
    inner: &'a mut dyn LogStore,
}

impl LogReplay for Guard<'_> {
    fn log(&self) -> &LogId {
        self.inner.log()
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        self.inner.replay(from)
    }
    fn head(&self) -> Option<ChainHead> {
        self.inner.head()
    }
}

#[async_trait::async_trait]
impl LogStore for Guard<'_> {
    async fn append(&mut self, records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        if let Some(foreign) = records.iter().find(|r| {
            !r.kind()
                .name()
                .is_some_and(|name| self.kinds.contains(name))
        }) {
            return Err(LogStoreError::Storage(
                format!(
                    "engine {} sealed {}, which it does not declare as its results",
                    self.engine,
                    foreign.kind().describe()
                )
                .into(),
            ));
        }
        self.inner.append(records).await
    }
}

struct Registered {
    engine: Box<dyn Engine>,
    out: Box<dyn EngineLog>,
    started: bool,
}

/// What one step did: each engine's name and the records it sealed.
pub type Step = Vec<(String, usize)>;

/// The bus: the registered engines and the one way they meet the logs.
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

/// The logs an engine subscribes to.
fn seen(logs: &Logs, subscription: &Subscription) -> Logs {
    logs.iter()
        .filter(|(log, _)| subscription.logs.contains(&log.kind))
        .map(|(log, reader)| (log.clone(), reader.clone()))
        .collect()
}

impl Bus {
    /// An empty bus.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an engine and its own log (data: the composition root builds the list).
    ///
    /// # Errors
    /// An engine with the same name is already registered.
    pub fn register(
        &mut self,
        engine: Box<dyn Engine>,
        out: Box<dyn EngineLog>,
    ) -> Result<(), EngineError> {
        let name = engine.name().to_owned();
        if self.engines.iter().any(|r| r.engine.name() == name) {
            return Err(EngineError::Duplicate(name));
        }
        self.engines.push(Registered {
            engine,
            out,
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

    /// Starts every engine not started yet: each rebuilds its state from its checkpoint and the
    /// logs it subscribes to, before any step.
    ///
    /// # Errors
    /// An engine refused (its reason).
    pub async fn start(&mut self, logs: &Logs) -> Result<(), EngineError> {
        for registered in &mut self.engines {
            if registered.started {
                continue;
            }
            let name = registered.engine.name().to_owned();
            let kinds = registered.engine.results();
            let logs = seen(logs, &registered.engine.subscribe());
            let mut out = Guard {
                engine: &name,
                kinds: &kinds,
                inner: registered.out.as_mut(),
            };
            registered
                .engine
                .start(&logs, &mut out)
                .await
                .map_err(|reason| EngineError::Engine {
                    engine: name.clone(),
                    reason,
                })?;
            registered.started = true;
        }
        Ok(())
    }

    /// Steps every engine to wall time `now` over the logs it subscribes to; an engine starts
    /// (rebuilds its state) on its first step.
    ///
    /// # Errors
    /// An engine refused (its reason), including a seal of a kind that is not its own.
    pub async fn step(&mut self, now: TimestampMs, logs: &Logs) -> Result<Step, EngineError> {
        let mut step = Vec::new();
        for registered in &mut self.engines {
            let name = registered.engine.name().to_owned();
            let kinds = registered.engine.results();
            let logs = seen(logs, &registered.engine.subscribe());
            let mut out = Guard {
                engine: &name,
                kinds: &kinds,
                inner: registered.out.as_mut(),
            };
            let refused = |reason: String| EngineError::Engine {
                engine: name.clone(),
                reason,
            };
            if !registered.started {
                registered
                    .engine
                    .start(&logs, &mut out)
                    .await
                    .map_err(refused)?;
                registered.started = true;
            }
            let sealed = registered
                .engine
                .step(now, &logs, &mut out)
                .await
                .map_err(refused)?;
            step.push((name, sealed));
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

    /// Every engine's health; an engine holding more than its declared memory is Degraded,
    /// whatever it says of itself.
    pub fn health(&self) -> Vec<(String, Health)> {
        self.engines
            .iter()
            .map(|r| {
                let held = r.engine.held_bytes();
                let budget = r.engine.limits().memory_bytes.get();
                let health = if held > budget {
                    Health::Degraded(format!("holds {held} bytes, over its budget of {budget}"))
                } else {
                    r.engine.health()
                };
                (r.engine.name().to_owned(), health)
            })
            .collect()
    }

    /// The bytes each engine holds now.
    pub fn held(&self) -> Vec<(String, u64)> {
        self.engines
            .iter()
            .map(|r| (r.engine.name().to_owned(), r.engine.held_bytes()))
            .collect()
    }

    /// Stops the bus, in reverse registration order (an engine registered later may read what
    /// an earlier one seals, so it stops first): each engine finishes through its sealing port,
    /// then its log closes. Steps run one at a time, so none is cut in half, and the bus spawns
    /// no task, so none is left behind. Every engine is stopped even when one fails.
    ///
    /// # Errors
    /// An engine did not finish or its log did not close (the first such reason).
    pub async fn stop(self) -> Result<(), EngineError> {
        let mut first = None;
        for mut registered in self.engines.into_iter().rev() {
            let name = registered.engine.name().to_owned();
            if registered.started {
                let kinds = registered.engine.results();
                let mut out = Guard {
                    engine: &name,
                    kinds: &kinds,
                    inner: registered.out.as_mut(),
                };
                if let Err(reason) = registered.engine.finish(&mut out).await {
                    first.get_or_insert(EngineError::Engine {
                        engine: name.clone(),
                        reason,
                    });
                }
            }
            if let Err(reason) = registered.out.close().await {
                first.get_or_insert(EngineError::Engine {
                    engine: name,
                    reason,
                });
            }
        }
        first.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests;
