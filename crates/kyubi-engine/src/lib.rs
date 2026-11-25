//! The engine core (refactor R1, "like a universal serial bus"): one contract every engine plugs
//! into, and the bus that runs registered engines over the logs. An engine says what it reads
//! (`subscribe`: logs, and kinds or owners), rebuilds its own state from the log (`start`),
//! advances on time (`step`), seals only its own record kinds (the bus's sealing port refuses
//! any other), answers questions (`look`), declares its budget (`limits`) and has a life
//! (`start`, `stop`, `health`). Engines are registered at the composition root as data; they
//! never talk to each other except through the bus (records and Look).

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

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

/// What may be done to an engine when the box is short (the health guard sheds load by class).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// Never paused or slowed (the collector and the log).
    Keep,
    /// Slowed, never paused (rules, writes).
    Essential,
    /// Paused, and catches up from the log when resumed (maths, learning, documents,
    /// generator, exports).
    Deferrable,
}

/// The budget an engine declares, visible to a health guard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// What may be done to it when the box is short.
    pub class: Class,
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
    /// How many records it is behind the logs it reads, when it knows (the health guard's
    /// lag watch); `None` when it cannot say.
    fn behind(&self) -> Option<u64> {
        None
    }
    /// The governor only (the health guard, named by [`Bus::govern`]): what the bus should do
    /// to the engines now, from their state. Any other engine's directives are never asked.
    fn directives(&mut self, engines: &[EngineState]) -> Vec<Directive> {
        let _ = engines;
        Vec::new()
    }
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
    /// Paused by the governor: not stepped until resumed (its position stays; it catches up).
    paused: bool,
    /// Stepped once every this many steps (1: every step).
    slow: u32,
    /// Steps since it was last stepped while slowed.
    skipped: u32,
    /// Its last start or step refused, with the reason: reported as Degraded until a step
    /// succeeds. A refusing engine never stops the others or the governor.
    failed: Option<String>,
}

/// One engine as the watch sees it, from outside the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Observed {
    /// When its current start or step began; `None` between steps.
    pub busy_since: Option<Instant>,
    /// When its last start or step returned.
    pub last_returned: Option<Instant>,
    /// Starts and steps that returned.
    pub returned: u64,
}

/// Independent observation of the bus (N08): readable from another task while a step is
/// running, so a stalled engine is seen even when it never returns to the bus.
#[derive(Debug, Clone, Default)]
pub struct Watch(Arc<Mutex<BTreeMap<String, Observed>>>);

impl Watch {
    fn begin(&self, engine: &str) {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        seen.entry(engine.to_owned()).or_default().busy_since = Some(Instant::now());
    }

    fn end(&self, engine: &str) {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let observed = seen.entry(engine.to_owned()).or_default();
        observed.busy_since = None;
        observed.last_returned = Some(Instant::now());
        observed.returned += 1;
    }

    /// Every engine's observation now.
    pub fn observed(&self) -> BTreeMap<String, Observed> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The engines whose current start or step has run longer than `limit` at `now`.
    pub fn stalled(&self, now: Instant, limit: Duration) -> Vec<String> {
        self.observed()
            .into_iter()
            .filter(|(_, o)| {
                o.busy_since
                    .is_some_and(|since| now.saturating_duration_since(since) > limit)
            })
            .map(|(name, _)| name)
            .collect()
    }
}

/// An engine whose finish did not return within the shutdown deadline. Its work is not dropped:
/// the owner decides whether to keep awaiting it (it then closes the engine's log) or to give up.
pub struct Unfinished {
    /// The engine.
    pub engine: String,
    /// Its finish, then its log's close.
    pub rest: EngineFuture<'static, Result<(), EngineError>>,
}

impl std::fmt::Debug for Unfinished {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unfinished")
            .field("engine", &self.engine)
            .finish_non_exhaustive()
    }
}

/// What a bounded stop did.
#[derive(Debug, Default)]
pub struct Stopped {
    /// Engines that finished or closed with an error, in stop order.
    pub errors: Vec<EngineError>,
    /// Engines still finishing at the deadline, each still owned (never dropped mid-write).
    pub unfinished: Vec<Unfinished>,
}

/// One engine's shutdown as an owned future: its finish through its sealing port, then its log.
fn shutdown(
    mut registered: Registered,
) -> (String, EngineFuture<'static, Result<(), EngineError>>) {
    let name = registered.engine.name().to_owned();
    let engine = name.clone();
    let rest = Box::pin(async move {
        let mut first = None;
        if registered.started {
            let kinds = registered.engine.results();
            let mut out = Guard {
                engine: &engine,
                kinds: &kinds,
                inner: registered.out.as_mut(),
            };
            if let Err(reason) = registered.engine.finish(&mut out).await {
                first = Some(EngineError::Engine {
                    engine: engine.clone(),
                    reason,
                });
            }
        }
        if let Err(reason) = registered.out.close().await {
            first.get_or_insert(EngineError::Engine { engine, reason });
        }
        first.map_or(Ok(()), Err)
    });
    (name, rest)
}

/// `work` if it returns before `deadline`, else `None` (`work` is left intact, not dropped).
async fn before<T>(
    work: &mut EngineFuture<'static, T>,
    deadline: &mut EngineFuture<'static, ()>,
) -> Option<T> {
    std::future::poll_fn(|cx| {
        if let std::task::Poll::Ready(value) = work.as_mut().poll(cx) {
            return std::task::Poll::Ready(Some(value));
        }
        deadline.as_mut().poll(cx).map(|()| None)
    })
    .await
}

/// An engine as the governor sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineState {
    /// Its name.
    pub name: String,
    /// Its class.
    pub class: Class,
    /// The bytes it holds, and its declared budget.
    pub held: u64,
    /// Its declared memory budget.
    pub budget: u64,
    /// Records behind its logs, when it knows.
    pub behind: Option<u64>,
    /// Whether it is paused.
    pub paused: bool,
    /// Stepped once every this many steps.
    pub slow: u32,
}

/// What the governor asks of the bus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Directive {
    /// Stop stepping a deferrable engine until resumed.
    Pause(String),
    /// Step it again (it catches up from the log).
    Resume(String),
    /// Step an essential or deferrable engine once every this many steps (1: every step).
    Slow(String, u32),
}

/// What one step did: each engine's name and the records it sealed.
pub type Step = Vec<(String, usize)>;

/// The bus: the registered engines and the one way they meet the logs.
#[derive(Default)]
pub struct Bus {
    engines: Vec<Registered>,
    /// Observed from outside while steps run.
    watch: Watch,
    /// The engine whose directives the bus applies (the health guard), when there is one.
    governor: Option<String>,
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
            paused: false,
            slow: 1,
            skipped: 0,
            failed: None,
        });
        Ok(())
    }

    /// Names the governor (the health guard): after each step, the bus asks it for directives
    /// and applies them. Only one; it must be registered and of class `Keep` (it is never shed).
    ///
    /// # Errors
    /// No such engine, or it is not of class `Keep`.
    pub fn govern(&mut self, name: &str) -> Result<(), EngineError> {
        let registered = self
            .engines
            .iter()
            .find(|r| r.engine.name() == name)
            .ok_or_else(|| EngineError::Unknown(name.to_owned()))?;
        if registered.engine.limits().class != Class::Keep {
            return Err(EngineError::Engine {
                engine: name.to_owned(),
                reason: "a governor is never shed: its class is keep".into(),
            });
        }
        self.governor = Some(name.to_owned());
        Ok(())
    }

    /// Every engine's state, as the governor sees it.
    pub fn states(&self) -> Vec<EngineState> {
        self.engines
            .iter()
            .map(|r| {
                let limits = r.engine.limits();
                EngineState {
                    name: r.engine.name().to_owned(),
                    class: limits.class,
                    held: r.engine.held_bytes(),
                    budget: limits.memory_bytes.get(),
                    behind: r.engine.behind(),
                    paused: r.paused,
                    slow: r.slow,
                }
            })
            .collect()
    }

    /// Applies one directive. A keep engine is never paused or slowed; an essential one is
    /// slowed, never paused.
    ///
    /// # Errors
    /// No such engine, or the directive is not allowed for its class.
    pub fn apply(&mut self, directive: &Directive) -> Result<(), EngineError> {
        let name = match directive {
            Directive::Pause(n) | Directive::Resume(n) | Directive::Slow(n, _) => n,
        };
        let registered = self
            .engines
            .iter_mut()
            .find(|r| r.engine.name() == name)
            .ok_or_else(|| EngineError::Unknown(name.clone()))?;
        let class = registered.engine.limits().class;
        let refused = |reason: &str| EngineError::Engine {
            engine: name.clone(),
            reason: reason.into(),
        };
        match directive {
            Directive::Pause(_) if class != Class::Deferrable => {
                return Err(refused("only a deferrable engine is paused"));
            }
            Directive::Slow(_, factor) if class == Class::Keep || *factor == 0 => {
                return Err(refused(
                    "a keep engine is never slowed, and a factor is at least 1",
                ));
            }
            Directive::Pause(_) => registered.paused = true,
            Directive::Resume(_) => {
                registered.paused = false;
                registered.slow = 1;
            }
            Directive::Slow(_, factor) => {
                registered.slow = *factor;
                registered.skipped = 0;
            }
        }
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
        // An engine that refuses never stops the others or the governor (N08): its refusal is
        // kept, it reports Degraded, and the first refusal is returned after the governor ran.
        let mut first = None;
        for registered in &mut self.engines {
            let name = registered.engine.name().to_owned();
            let kinds = registered.engine.results();
            let logs = seen(logs, &registered.engine.subscribe());
            let mut out = Guard {
                engine: &name,
                kinds: &kinds,
                inner: registered.out.as_mut(),
            };
            if !registered.started {
                self.watch.begin(&name);
                let started = registered.engine.start(&logs, &mut out).await;
                self.watch.end(&name);
                match started {
                    Ok(()) => registered.started = true,
                    Err(reason) => {
                        registered.failed = Some(reason.clone());
                        first.get_or_insert(EngineError::Engine {
                            engine: name.clone(),
                            reason,
                        });
                        step.push((name, 0));
                        continue;
                    }
                }
            }
            // Paused, or slowed and not its turn: not stepped (its position stays).
            if registered.paused {
                step.push((name, 0));
                continue;
            }
            if registered.slow > 1 {
                registered.skipped += 1;
                if registered.skipped < registered.slow {
                    step.push((name, 0));
                    continue;
                }
                registered.skipped = 0;
            }
            self.watch.begin(&name);
            let stepped = registered.engine.step(now, &logs, &mut out).await;
            self.watch.end(&name);
            match stepped {
                Ok(sealed) => {
                    registered.failed = None;
                    step.push((name, sealed));
                }
                Err(reason) => {
                    registered.failed = Some(reason.clone());
                    first.get_or_insert(EngineError::Engine {
                        engine: name.clone(),
                        reason,
                    });
                    step.push((name, 0));
                }
            }
        }
        if let Some(governor) = self.governor.clone() {
            let states = self.states();
            let directives = self
                .engines
                .iter_mut()
                .find(|r| r.engine.name() == governor)
                .map(|r| r.engine.directives(&states))
                .unwrap_or_default();
            for directive in directives {
                // A directive the bus refuses changes nothing; the governor sees the states
                // again on the next step.
                let _ = self.apply(&directive);
            }
        }
        first.map_or(Ok(step), Err)
    }

    /// The bus's watch: observe engines from another task, even while a step never returns.
    pub fn watch(&self) -> Watch {
        self.watch.clone()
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
                } else if let Some(reason) = &r.failed {
                    Health::Degraded(format!("its last step was refused: {reason}"))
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
        for registered in self.engines.into_iter().rev() {
            let (_, rest) = shutdown(registered);
            if let Err(error) = rest.await {
                first.get_or_insert(error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// Stops the bus as [`Bus::stop`], but waits at most one `deadline` per engine (N08): an
    /// engine whose finish has not returned by then is handed back, still owned and never
    /// dropped mid-write, and the engines registered before it are still finished and their
    /// logs closed. `deadline` makes a fresh deadline (the host's timer and setting).
    pub async fn stop_within(
        self,
        mut deadline: impl FnMut() -> EngineFuture<'static, ()>,
    ) -> Stopped {
        let mut stopped = Stopped::default();
        for registered in self.engines.into_iter().rev() {
            let (engine, mut rest) = shutdown(registered);
            match before(&mut rest, &mut deadline()).await {
                Some(Ok(())) => {}
                Some(Err(error)) => stopped.errors.push(error),
                None => stopped.unfinished.push(Unfinished { engine, rest }),
            }
        }
        stopped
    }
}

#[cfg(test)]
mod tests;
