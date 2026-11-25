//! Deterministic transitions over sealed ticks and source positions; no ambient I/O.
use std::collections::{BTreeMap, BTreeSet};
pub mod checkpoint;
pub(crate) mod recovery;
mod slots;
use crate::{
    model::Model,
    plan::{self, Plan, Policy, Trigger},
    world::{InstanceView, World, expand},
};
use kyubi_core::{Envelope, Hash32, LogId, LogKind, Record, RecordRef, SeqId};
use kyubi_expr::evaluate::{self, Evaluated, View};
use kyubi_rules_contract::rules::{
    ActionRequest, ActionRetraction, BindingId, Bytes, Decision, Episode, HealthState,
    IncidentEvent, IncidentKind, InstanceKey, Position, Quality, ResultTruth, RuleHealth,
    RuleResult, RuleSkip, RulesRecord, SiteId, SkipReason, Tick, Truth, Value, WindowKey,
    action_id,
};
use kyubi_rules_lang::{expression::Expression, pack::Pack};
use slots::{RuleSlots, Slots, Small};

/// An engine refusal never advances the caller's durable input bookmark.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Admission refuses a rule, preserving its cause.
    #[error(transparent)]
    Plan(#[from] plan::Error),
    /// Evaluation exhausted a bound or encountered an invalid expression.
    #[error(transparent)]
    Expression(#[from] evaluate::Error),
    /// Unit conversion/catalogue error.
    #[error(transparent)]
    Unit(#[from] kyubi_rules_lang::pack::Error),
    /// History cannot retain all still-needed evidence.
    #[error(transparent)]
    History(#[from] kyubi_expr::history::Error),
    /// Frozen encoding/identifier failure.
    #[error(transparent)]
    Value(#[from] kyubi_core::ValueError),
    /// A rules value or record its owner refuses.
    #[error("{0}")]
    Rules(#[from] kyubi_rules_contract::rules::RulesError),
    /// Positions, time or sequences went backwards or skipped evidence.
    #[error("invalid tick or noncontiguous merged position")]
    Order,
    /// Opaque checkpoint state cannot be decoded by this engine version.
    #[error("unsupported checkpoint state format {0}")]
    CheckpointFormat(u32),
    /// Named invalid evidence or admission refusal.
    #[error("rules evidence refused: {0}")]
    Evidence(String),
    /// Definition bytes must remain valid UTF-8.
    #[error(transparent)]
    Utf8(#[from] std::str::Utf8Error),
    /// Checkpoint serialization cause.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// Checkpoint envelope encoding cause.
    #[error(transparent)]
    Decode(#[from] kyubi_core::DecodeError),
}
#[derive(Debug, Clone)]
struct Pending {
    window: WindowKey,
    end: i64,
    previous: Option<RuleResult>,
}
/// The part of a result that "last value" readers rebuild: sealed only when it changes.
#[derive(Debug, Clone, PartialEq)]
struct Outcome {
    truth: ResultTruth,
    value: Value,
    complete: bool,
    quality: Quality,
}
/// The last sealed result of a slot, as the checkpoint ("birth") carries it.
#[derive(Debug, Clone, PartialEq)]
pub struct Last {
    /// Flag truth, or not a flag.
    pub truth: ResultTruth,
    /// Value carried with the result.
    pub value: Value,
    /// Whether known inputs decided it.
    pub complete: bool,
    /// Good or uncertain.
    pub quality: Quality,
    /// Event time of the sealed result.
    pub event_time: i64,
    /// Whether the sealed result was final.
    pub final_result: bool,
}
impl Last {
    fn of(r: &RuleResult) -> Self {
        Self {
            truth: r.truth,
            value: r.value.clone(),
            complete: r.complete,
            quality: r.quality,
            event_time: r.event_time,
            final_result: r.final_result,
        }
    }
    fn same(&self, o: &Outcome) -> bool {
        self.truth == o.truth
            && self.value == o.value
            && self.complete == o.complete
            && self.quality == o.quality
    }
}
#[derive(Debug, Clone, Default)]
struct Slot {
    /// Transaction that last journaled this slot (runtime only; never checkpointed).
    journaled: u64,
    last: Option<Last>,
    windows: Small<Hash32, Pending>,
    last_values: Small<String, Value>,
    edges: Small<usize, Truth>,
    last_every: Small<usize, i64>,
    incident: Option<IncidentEvent>,
    incident_start: Option<i64>,
    incident_provisional: bool,
    incident_unknown: bool,
    early_actions: Vec<Hash32>,
    cooldown: Option<i64>,
    cooldown_unknown: bool,
    action_budget: Option<(i64, usize)>,
    budget_unknown_until: Option<i64>,
    unavailable: Option<i64>,
    health: bool,
    closed_until: Option<i64>,
}
type PendingDefinitions = BTreeMap<String, (Option<Vec<u8>>, Option<Vec<u8>>)>;
/// Pure engine state. Hosts persist returned envelopes before calling the next tick.
/// A single site engine owns one rules log; replicas/rehearsals use a separate report sink.
#[derive(Debug, Clone)]
pub struct Engine {
    pub(crate) site: SiteId,
    pub(crate) log: LogId,
    pub(crate) policy: Policy,
    pub(crate) base_policy: Policy,
    pub(crate) plans: Vec<std::sync::Arc<Plan>>,
    pub(crate) pack: Pack,
    pub(crate) world: World,
    slots: Slots,
    consumers: BTreeSet<String>,
    blocked: BTreeSet<String>,
    /// Rules paused by a person (a `RuleRunState` in the definitions input): not evaluated
    /// until resumed, like a blocked rule.
    paused: BTreeSet<String>,
    refused_cycles: BTreeSet<String>,
    degraded: BTreeMap<String, String>,
    chained: BTreeMap<(String, String, String), RuleResult>,
    chained_refs: BTreeMap<(Hash32, u32), (RecordRef, Hash32)>,
    positions: BTreeMap<LogId, u64>,
    input_heads: BTreeMap<LogId, Hash32>,
    pending_definitions: PendingDefinitions,
    now: Option<i64>,
    next_wake: Option<i64>,
    head: Option<kyubi_core::ChainHead>,
    pub(crate) retained: Vec<(LogId, std::sync::Arc<Envelope>, i64)>,
    retained_sizes: BTreeMap<(LogId, SeqId), usize>,
    retained_bytes: usize,
    /// While a tick is open: what it changed in the retained evidence, to undo it without a
    /// copy (the evidence grows with the retained window).
    retained_journal: Option<RetainedJournal>,
    intent_policy: Hash32,
    order: PlanOrder,
    meter: Option<Meter>,
    phases: Phases,
    phases_last_records: usize,
    derived: Derived,
}
/// Derived, memory-only lookups that turn names into row numbers once (caches: rebuilt
/// from the read tables and the slot rows; forgotten whenever metadata, plans or slot
/// numbering change, which only costs rebuilding them).
#[derive(Debug, Clone, Default)]
struct Derived {
    /// Identity of the plans these were built for.
    plans: Vec<usize>,
    /// Per plan (by position): its members' slot rows for the context version last used.
    binds: Vec<Option<Bind>>,
    /// Per context version, per channel number: the slots a reading on it wakes, in plan
    /// order and then thing name order.
    wakes: BTreeMap<String, Vec<Option<std::sync::Arc<[Target]>>>>,
}
/// A plan's members in one context version, as slot rows (and read-table rows, when the
/// table's rows are exactly these members).
#[derive(Debug, Clone)]
struct Bind {
    version: String,
    rule: usize,
    members: std::sync::Arc<Vec<String>>,
    slots: std::sync::Arc<[u32]>,
    table: Option<std::sync::Arc<crate::world::PlanTable>>,
}
/// One slot a reading wakes: its plan position, slot row and read-table row.
#[derive(Debug, Clone, Copy)]
struct Target {
    plan: u32,
    slot: u32,
    row: Option<u32>,
}
/// One slot visit of a pass, by numbers.
struct Visit<'w> {
    /// Which reading of a batched pass (0 otherwise): records are sealed in this order.
    key: usize,
    at: i64,
    trigger: &'w RecordRef,
    slot: u32,
    row: Option<u32>,
    /// A repeated reading: (its time, the time of the value it repeats, next later reading).
    repeat: Option<(i64, i64, i64)>,
    /// Next context, pack or setting effective after the repeat.
    metadata: i64,
}
/// One rule's share of a pass: its slot rows (taken out of the engine), its visits in
/// order, and the unsealed records each produced. Runs on any worker.
struct Lane<'w> {
    plan: std::sync::Arc<Plan>,
    rule: usize,
    rows: RuleSlots,
    table: Option<std::sync::Arc<crate::world::PlanTable>>,
    sleeps: bool,
    is_tick: bool,
    generation: Option<u64>,
    visits: Vec<Visit<'w>>,
    records: Vec<(usize, Vec<RulesRecord>)>,
    visited: u64,
    error: Option<Error>,
}
impl Lane<'_> {
    fn run(&mut self, ctx: &Ctx<'_>, now: i64, model: &dyn Model) {
        let plan = self.plan.clone();
        let hold = plan.inputs.values().map(|i| i.hold).min().unwrap_or(0);
        let single = plan.inputs.len() == 1;
        let table = self.table.clone();
        for visit in &self.visits {
            let row = |rows: &RuleSlots| match (&table, visit.row) {
                (Some(table), Some(row)) => Some((table.as_ref(), row)),
                _ => ctx.world.row(&plan, rows.name(visit.slot), visit.at),
            };
            // A sleeping slot stays asleep through its due time and through readings that
            // repeat its held value; anything else wakes it for a full visit.
            if self.sleeps {
                let asleep = self.rows.asleep[visit.slot as usize];
                let keep = asleep.is_some_and(|(since, until)| {
                    if self.is_tick {
                        visit.at < until
                    } else {
                        visit.repeat.is_some_and(|(at, previous, _)| {
                            at >= since
                                && at < until
                                && at.abs_diff(previous) <= hold.unsigned_abs()
                        })
                    }
                });
                let next = match (keep, self.is_tick, asleep, visit.repeat) {
                    (true, false, Some((since, _)), Some((at, _, later))) => {
                        let until = if single {
                            at.saturating_add(hold.abs())
                                .saturating_add(1)
                                .min(later)
                                .min(visit.metadata)
                        } else {
                            let r = row(&self.rows);
                            ctx.wake_at(&plan, self.rows.name(visit.slot), r, at, model)
                        };
                        Some((since, until))
                    }
                    (true, _, asleep, _) => asleep,
                    (false, ..) => None,
                };
                self.rows.asleep[visit.slot as usize] = next;
                if keep {
                    continue;
                }
            }
            self.visited += 1;
            let r = row(&self.rows);
            let (name, slot) = self.rows.write(visit.slot, self.generation);
            let mut records = Vec::new();
            let visited = ctx.visit(
                &plan,
                name,
                r,
                slot,
                visit.at,
                now,
                visit.trigger,
                self.is_tick,
                model,
                &mut records,
            );
            let sleep = match &visited {
                Ok(Some((false, Some(complete)))) => {
                    self.sleeps
                        && slot.windows.is_empty()
                        && (*complete || slot.health)
                        && !ctx.degraded.contains_key(plan.id.as_str())
                }
                _ => false,
            };
            if sleep {
                let until = ctx.wake_at(&plan, self.rows.name(visit.slot), r, visit.at, model);
                self.rows.asleep[visit.slot as usize] = Some((visit.at, until));
            }
            if !records.is_empty() {
                self.records.push((visit.key, records));
            }
            if let Err(error) = visited {
                self.error = Some(error);
                return;
            }
        }
    }
}
/// The lane's sleep test, applied while building visits (see `Lane::run`, which applies
/// the same test): `true` when the slot stays asleep and needs no visit; a repeat extends
/// the sleep. Rules with several inputs, whose extension needs a full wake-up computation,
/// are left to the lane.
fn settle(
    rows: &mut RuleSlots,
    sleep: Sleep,
    slot: u32,
    at: i64,
    is_tick: bool,
    repeat: Option<(i64, i64, i64)>,
    metadata: i64,
) -> bool {
    let Sleep {
        sleeps,
        single,
        hold,
    } = sleep;
    if !sleeps {
        return false;
    }
    let Some((since, until)) = rows.asleep.get(slot as usize).copied().flatten() else {
        return false;
    };
    if is_tick {
        return at < until;
    }
    match repeat {
        Some((at, previous, later))
            if single
                && at >= since
                && at < until
                && at.abs_diff(previous) <= hold.unsigned_abs() =>
        {
            let until = at
                .saturating_add(hold.abs())
                .saturating_add(1)
                .min(later)
                .min(metadata);
            rows.asleep[slot as usize] = Some((since, until));
            true
        }
        _ => false,
    }
}
/// What a rule's sleep test needs, worked out once per rule.
#[derive(Debug, Clone, Copy)]
struct Sleep {
    sleeps: bool,
    single: bool,
    hold: i64,
}
impl Sleep {
    fn of(plan: &Plan) -> Self {
        Self {
            sleeps: can_sleep(plan),
            single: plan.inputs.len() == 1,
            hold: plan.inputs.values().map(|i| i.hold).min().unwrap_or(0),
        }
    }
}
/// Whether a rule's slots can sleep: on-change triggers over its own inputs only, no
/// windows, no selector, no set or chained inputs. Everything else is visited every tick.
fn can_sleep(plan: &Plan) -> bool {
    !plan.across
        && plan.selector.is_none()
        && plan.windows.is_empty()
        && !plan.triggers.is_empty()
        && plan
            .triggers
            .iter()
            .all(|t| matches!(t, Trigger::Change(_, _)))
        && plan.inputs.values().all(|i| i.of.get("result").is_none())
}
/// A reading that repeats the held value: same value and quality as the latest earlier
/// reading, in time order, inside that reading's hold, with no gap or metadata between.
struct Repeat {
    at: i64,
    since: i64,
    /// Earliest later-dated reading of the channel, if any.
    later: i64,
}
/// Where the last tick's time went, in nanoseconds of the injected meter clock. Measured
/// only when a meter is injected; never part of state, records or their order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct Phases {
    /// Validating and merging the tick's input records into the evaluation world.
    pub inputs: u64,
    /// Evaluating woken slots (triggers, windows, results, incidents), excluding encode.
    pub evaluate: u64,
    /// Encoding and sealing output records, including checkpoints.
    pub encode: u64,
    /// Pruning evidence and history no longer needed by any open window.
    pub retain: u64,
    /// Scheduling the next wake-up.
    pub wake: u64,
    /// Building read tables (members, points, channels) after a context or plan change.
    pub rebuild: u64,
    /// Durable append of the output (host only).
    pub append: u64,
    /// Slots evaluated in this tick.
    pub slots: u64,
    /// Records sealed in this tick.
    pub records: u64,
}
#[derive(Clone)]
struct Meter(std::sync::Arc<dyn kyubi_retry::Clock>);
impl std::fmt::Debug for Meter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Meter")
    }
}
/// What undoes a tick: the engine without its slots as it was before (slots are restored
/// from their own journal of first writes).
#[derive(Debug)]
pub(crate) struct Undo {
    base: Box<Engine>,
}
/// What an open tick did to the retained evidence.
#[derive(Debug, Clone, Default)]
struct RetainedJournal {
    /// The byte count before the tick.
    bytes: usize,
    /// In order: evidence added (its key), or removed (where it stood, it, its size).
    changes: Vec<RetainedChange>,
}
/// One retained piece of evidence: its log, its envelope, its event time.
type Evidence = (LogId, std::sync::Arc<Envelope>, i64);
/// Removed evidence, with where it stood and its counted size.
type RemovedEvidence = (usize, Evidence, Option<usize>);
#[derive(Debug, Clone)]
enum RetainedChange {
    /// A pruning pass begins: its removals' indices are of the list as it stood here.
    Pass,
    Added((LogId, SeqId)),
    Removed(usize, Evidence, Option<usize>),
}
/// Plan position by rule id, rebuilt whenever the admitted plans change (checked by identity).
#[derive(Debug, Clone, Default)]
struct PlanOrder {
    plans: Vec<usize>,
    index: std::sync::Arc<BTreeMap<String, usize>>,
}
impl Engine {
    fn plan_order(&mut self) -> std::sync::Arc<BTreeMap<String, usize>> {
        let current = self
            .plans
            .iter()
            .map(|p| std::sync::Arc::as_ptr(p) as usize)
            .collect::<Vec<_>>();
        if current != self.order.plans {
            self.order.index = std::sync::Arc::new(
                self.plans
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (p.id.as_str().to_owned(), i))
                    .collect(),
            );
            self.order.plans = current;
        }
        self.order.index.clone()
    }
    /// Construct a single-site evaluator from explicitly admitted plans and captured pack data.
    /// # Errors
    /// Refuses wrong output log and invalid bounds. Invalid graph components get
    /// per-rule health at the first tick; independent components still run.
    pub fn new(
        site: SiteId,
        log: LogId,
        plans: Vec<Plan>,
        pack: Pack,
        policy: Policy,
        intent_policy: Hash32,
    ) -> Result<Self, Error> {
        if log.kind != LogKind::Rules {
            return Err(Error::Evidence("output must be a rules log".into()));
        }
        policy.validate()?;
        pack.validate()?;
        if plans.iter().any(|p| p.site != site) {
            return Err(Error::Evidence("binding belongs to another site".into()));
        }
        if plans.len() > policy.rules {
            return Err(plan::Error::Policy("rules").into());
        }
        let mut indexes = plan::ready(&plans, &policy);
        let ready = indexes.iter().copied().collect::<BTreeSet<_>>();
        indexes.extend((0..plans.len()).filter(|i| !ready.contains(i)));
        let plans = indexes
            .into_iter()
            .map(|i| std::sync::Arc::new(plans[i].clone()))
            .collect::<Vec<_>>();
        Ok(Self {
            site,
            log,
            base_policy: policy.clone(),
            policy,
            consumers: consumers(&plans),
            blocked: BTreeSet::new(),
            paused: BTreeSet::new(),
            refused_cycles: BTreeSet::new(),
            degraded: BTreeMap::new(),
            plans,
            pack,
            world: World::default(),
            slots: Slots::default(),
            chained: BTreeMap::new(),
            chained_refs: BTreeMap::new(),
            positions: BTreeMap::new(),
            input_heads: BTreeMap::new(),
            pending_definitions: BTreeMap::new(),
            now: None,
            next_wake: None,
            head: None,
            retained: Vec::new(),
            retained_sizes: BTreeMap::new(),
            retained_bytes: 0,
            retained_journal: None,
            intent_policy,
            order: PlanOrder::default(),
            meter: None,
            phases: Phases::default(),
            phases_last_records: 0,
            derived: Derived::default(),
        })
    }
    /// What one slot visit reads, borrowed from this engine.
    pub(crate) fn ctx(&self) -> Ctx<'_> {
        Ctx {
            site: &self.site,
            policy: &self.policy,
            pack: &self.pack,
            world: &self.world,
            chained: &self.chained,
            chained_refs: &self.chained_refs,
            consumers: &self.consumers,
            degraded: &self.degraded,
            intent_policy: self.intent_policy,
        }
    }
    /// Seal records produced by a visit, in their order.
    fn seal_all(
        &mut self,
        records: Vec<RulesRecord>,
        out: &mut Vec<Envelope>,
    ) -> Result<(), Error> {
        for record in records {
            self.emit(record, out)?;
        }
        Ok(())
    }
    pub(crate) fn health(
        &mut self,
        plan: &Plan,
        instance: &str,
        state: HealthState,
        since: i64,
        detail: &str,
        out: &mut Vec<Envelope>,
    ) -> Result<(), Error> {
        let mut records = Vec::new();
        self.ctx()
            .health(plan, instance, state, since, detail, &mut records)?;
        self.seal_all(records, out)
    }
    /// Measure each tick's phases with this monotonic clock (diagnostics only).
    pub fn meter(&mut self, clock: std::sync::Arc<dyn kyubi_retry::Clock>) {
        self.meter = Some(Meter(clock));
    }
    /// Phase timings of the last tick; all zero without a meter.
    pub fn phases(&self) -> Phases {
        self.phases
    }
    pub(crate) fn record_append(&mut self, nanos: u64) {
        self.phases.append = nanos;
    }
    pub(crate) fn clock(&self) -> u64 {
        self.meter
            .as_ref()
            .map(|m| u64::try_from(m.0.now().as_nanos()).unwrap_or(u64::MAX))
            .unwrap_or(0)
    }
    /// Bytes of evidence this engine keeps for its checkpoint (bounded by its rule state budget).
    pub fn retained_bytes(&self) -> usize {
        self.retained_bytes
    }

    /// Effective runtime bounds after the latest sealed tick.
    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    fn effective_policy(&self, at: i64) -> Result<Policy, Error> {
        let mut policy = self.base_policy.clone();
        let pack = self.world.pack(at).map(|p| &p.value).unwrap_or(&self.pack);
        for (name, target) in [
            ("tick_interval", &mut policy.tick_interval),
            ("checkpoint_interval", &mut policy.checkpoint_interval),
            ("max_source_skew", &mut policy.max_source_skew),
        ] {
            let value = self.world.setting(name, at);
            if value == Value::Unknown {
                continue;
            }
            let (number, unit) = match &value {
                Value::Integer(n, u) => (*n as f64, u.as_str()),
                Value::Quantity(n, u) => (n.get(), u.as_str()),
                _ => {
                    return Err(Error::Evidence(format!(
                        "setting {name} requires a duration"
                    )));
                }
            };
            let millis = if unit.is_empty() {
                number
            } else {
                pack.convert(number, unit, "ms")?.get()
            };
            if !millis.is_finite()
                || millis.fract() != 0.0
                || millis < 0.0
                || millis >= i64::MAX as f64
            {
                return Err(Error::Evidence(format!(
                    "setting {name} is not a bounded millisecond duration"
                )));
            }
            *target = millis as i64;
        }
        for (name, target) in [
            ("checkpoint_bytes", &mut policy.checkpoint_bytes),
            ("rule_state_budget", &mut policy.rule_state_budget),
            ("evaluation_workers", &mut policy.evaluation_workers),
        ] {
            match self.world.setting(name, at) {
                Value::Unknown => {}
                Value::Integer(n, unit) if unit.is_empty() || unit == "1" => {
                    *target = usize::try_from(n)
                        .map_err(|_| Error::Evidence(format!("setting {name} must be positive")))?;
                }
                _ => {
                    return Err(Error::Evidence(format!(
                        "setting {name} requires an integer count"
                    )));
                }
            }
        }
        for name in self
            .world
            .settings
            .keys()
            .filter(|name| name.starts_with("input_rate."))
        {
            match self.world.setting(name, at) {
                Value::Unknown => {}
                Value::Integer(n, unit) if unit.is_empty() || unit == "1" => {
                    let rate = u64::try_from(n)
                        .map_err(|_| Error::Evidence(format!("setting {name} must be positive")))?;
                    policy
                        .input_rates
                        .insert(name["input_rate.".len()..].into(), rate);
                }
                _ => {
                    return Err(Error::Evidence(format!(
                        "setting {name} requires an integer samples-per-second rate"
                    )));
                }
            }
        }
        policy.validate()?;
        Ok(policy)
    }
    /// Last computed envelope; the host is responsible for durably sealing it before advancing.
    pub fn head(&self) -> Option<kyubi_core::ChainHead> {
        self.head
    }
    /// Input positions captured in the last accepted tick.
    pub fn positions(&self) -> Vec<Position> {
        self.positions
            .iter()
            .map(|(log, seq)| Position {
                log: log.clone(),
                seq: *seq,
            })
            .collect()
    }
    /// Compute one transaction from exactly the evidence named by a tick.
    /// On any error this object is unchanged. Persist every returned record in order;
    /// after a partial write, recovery compares the existing tail before appending.
    /// # Errors
    /// Refuses nonmonotonic time, missing/reordered evidence, state or expression budget overruns.
    pub fn tick(
        &mut self,
        tick: Tick,
        rows: BTreeMap<LogId, Vec<Envelope>>,
        model: &dyn Model,
    ) -> Result<Vec<Envelope>, Error> {
        if self.next_wake.is_some_and(|wake| tick.event_time < wake)
            && self.now.is_some_and(|now| tick.event_time > now)
            && tick.event_time.rem_euclid(self.policy.tick_interval) == 0
            && tick.positions == self.positions()
            && rows
                .iter()
                .all(|(log, values)| values.is_empty() && self.positions.contains_key(log))
        {
            RulesRecord::Tick(tick.clone()).validate()?;
            self.phases = Phases::default();
            let mut output = Vec::new();
            self.emit(RulesRecord::Tick(tick.clone()), &mut output)?;
            self.now = Some(tick.event_time);
            return Ok(output);
        }
        let (output, undo) = self.transaction(tick, rows, model)?;
        self.commit(undo);
        Ok(output)
    }
    /// Evaluate one tick in place and keep what it needs to be undone. The caller seals the
    /// output, then commits; if sealing fails it rolls back and the engine is as before.
    /// No copy of the slots is made: only slots the tick writes are saved, on first write.
    /// # Errors
    /// As `tick`; on error the engine is already rolled back.
    pub(crate) fn transaction(
        &mut self,
        tick: Tick,
        rows: BTreeMap<LogId, Vec<Envelope>>,
        model: &dyn Model,
    ) -> Result<(Vec<Envelope>, Undo), Error> {
        let undo = self.begin();
        match self.apply_tick(tick, rows, model) {
            Ok(output) => Ok((output, undo)),
            Err(error) => {
                self.rollback(undo);
                Err(error)
            }
        }
    }
    fn begin(&mut self) -> Undo {
        // The slots and the reading histories (the parts that grow with rules and with the
        // retained window) are not copied: each keeps a journal of what the tick changes.
        let slots = std::mem::take(&mut self.slots);
        let derived = std::mem::take(&mut self.derived);
        let histories = std::mem::take(&mut self.world.histories);
        let times = std::mem::take(&mut self.world.reading_times);
        let retained = std::mem::take(&mut self.retained);
        let sizes = std::mem::take(&mut self.retained_sizes);
        let base = Box::new(self.clone());
        self.slots = slots;
        self.derived = derived;
        self.world.histories = histories;
        self.world.reading_times = times;
        self.retained = retained;
        self.retained_sizes = sizes;
        self.slots.begin();
        self.world.histories.begin();
        self.world.begin_times();
        self.retained_journal = Some(RetainedJournal {
            bytes: self.retained_bytes,
            changes: Vec::new(),
        });
        Undo { base }
    }
    /// Keep a sealed tick's changes.
    pub(crate) fn commit(&mut self, _undo: Undo) {
        self.slots.commit();
        self.world.histories.commit();
        self.world.commit_times();
        self.retained_journal = None;
    }
    /// Undo what the tick did to the retained evidence: removals put back where they stood,
    /// additions taken off, the byte count as it was.
    fn rollback_retained(&mut self) {
        let Some(journal) = self.retained_journal.take() else {
            return;
        };
        let mut removed = Vec::new();
        let put_back = |retained: &mut Vec<_>,
                        sizes: &mut BTreeMap<(LogId, SeqId), usize>,
                        removed: &mut Vec<RemovedEvidence>| {
            // One pruning pass: its indices are of the list before it, so ascending.
            removed.sort_by_key(|(index, _, _)| *index);
            for (index, item, size) in removed.drain(..) {
                if let Some(size) = size {
                    sizes.insert((item.0.clone(), item.1.id()), size);
                }
                retained.insert(index.min(retained.len()), item);
            }
        };
        for change in journal.changes.into_iter().rev() {
            match change {
                RetainedChange::Removed(index, item, size) => removed.push((index, item, size)),
                RetainedChange::Pass => {
                    put_back(&mut self.retained, &mut self.retained_sizes, &mut removed);
                }
                RetainedChange::Added(key) => {
                    put_back(&mut self.retained, &mut self.retained_sizes, &mut removed);
                    self.retained.pop();
                    self.retained_sizes.remove(&key);
                }
            }
        }
        put_back(&mut self.retained, &mut self.retained_sizes, &mut removed);
        self.retained_bytes = journal.bytes;
    }
    /// Return to the state before the tick: saved slots and histories restored, the rest put
    /// back.
    pub(crate) fn rollback(&mut self, undo: Undo) {
        self.slots.rollback();
        self.world.histories.rollback();
        self.world.rollback_times();
        self.rollback_retained();
        let slots = std::mem::take(&mut self.slots);
        let histories = std::mem::take(&mut self.world.histories);
        let times = std::mem::take(&mut self.world.reading_times);
        let retained = std::mem::take(&mut self.retained);
        let sizes = std::mem::take(&mut self.retained_sizes);
        let bytes = self.retained_bytes;
        let meter = self.meter.take();
        let phases = self.phases;
        *self = *undo.base;
        self.slots = slots;
        self.world.histories = histories;
        self.world.reading_times = times;
        self.retained = retained;
        self.retained_sizes = sizes;
        self.retained_bytes = bytes;
        self.meter = meter;
        self.phases = phases;
        // Dormancy is a cache; after an undo every slot is visited again.
        self.forget();
    }
    /// The same configuration with no state, left in place while a worker owns the engine.
    /// If the worker is lost, this is what remains: recover it from the rules log.
    pub(crate) fn shell(&self) -> Self {
        Self {
            site: self.site.clone(),
            log: self.log.clone(),
            policy: self.policy.clone(),
            base_policy: self.base_policy.clone(),
            plans: self.plans.clone(),
            pack: self.pack.clone(),
            world: World::default(),
            slots: Slots::default(),
            consumers: self.consumers.clone(),
            blocked: self.blocked.clone(),
            paused: BTreeSet::new(),
            refused_cycles: self.refused_cycles.clone(),
            degraded: BTreeMap::new(),
            chained: BTreeMap::new(),
            chained_refs: BTreeMap::new(),
            positions: BTreeMap::new(),
            input_heads: BTreeMap::new(),
            pending_definitions: BTreeMap::new(),
            now: None,
            next_wake: None,
            head: None,
            retained: Vec::new(),
            retained_sizes: BTreeMap::new(),
            retained_bytes: 0,
            retained_journal: None,
            intent_policy: self.intent_policy,
            order: PlanOrder::default(),
            meter: self.meter.clone(),
            phases: Phases::default(),
            phases_last_records: 0,
            derived: Derived::default(),
        }
    }
    /// Drop the retained evidence `keep` refuses, journalled while a tick is open.
    fn drop_evidence(&mut self, keep: impl Fn(&LogId, &Envelope) -> bool) {
        if let Some(journal) = &mut self.retained_journal {
            journal.changes.push(RetainedChange::Pass);
        }
        let before = std::mem::take(&mut self.retained);
        let mut kept = Vec::with_capacity(before.len());
        for (index, item) in before.into_iter().enumerate() {
            if keep(&item.0, &item.1) {
                kept.push(item);
            } else {
                let key = (item.0.clone(), item.1.id());
                let size = self.retained_sizes.remove(&key);
                self.retained_bytes = self.retained_bytes.saturating_sub(size.unwrap_or(0));
                if let Some(journal) = &mut self.retained_journal {
                    journal
                        .changes
                        .push(RetainedChange::Removed(index, item, size));
                }
            }
        }
        self.retained = kept;
    }
    fn retain_evidence(&mut self, log: LogId, envelope: Envelope, at: i64) {
        let bytes = Envelope::stored_len(envelope.record());
        self.retained_bytes = self.retained_bytes.saturating_add(bytes);
        self.retained_sizes
            .insert((log.clone(), envelope.id()), bytes);
        if let Some(journal) = &mut self.retained_journal {
            journal
                .changes
                .push(RetainedChange::Added((log.clone(), envelope.id())));
        }
        self.retained.push((log, std::sync::Arc::new(envelope), at));
    }
    fn emit(&mut self, record: RulesRecord, out: &mut Vec<Envelope>) -> Result<(), Error> {
        let started = self.clock();
        let result = self.seal(record, out);
        self.phases.encode += self.clock().saturating_sub(started);
        self.phases.records += 1;
        result
    }
    fn seal(&mut self, record: RulesRecord, out: &mut Vec<Envelope>) -> Result<(), Error> {
        if out.len() >= self.policy.output_records_per_tick {
            return Err(Error::Evidence(
                "output_records_per_tick exceeded; bookmark not advanced".into(),
            ));
        }
        let seq = self
            .head
            .as_ref()
            .map(|h| h.id().next())
            .transpose()?
            .unwrap_or(SeqId::FIRST);
        let previous = self
            .head
            .as_ref()
            .map(|h| *h.hash())
            .unwrap_or_else(|| self.log.genesis());
        let envelope = Envelope::seal(seq, previous, record.into_record()?);
        if let Some(RulesRecord::RuleResult(r)) = crate::rules_of(envelope.record()) {
            let consumed = self.consumers.contains(r.rule_id.as_str());
            if consumed || !r.final_result {
                self.chained_refs.insert(
                    (r.result_key, r.revision),
                    (
                        RecordRef {
                            log: self.log.clone(),
                            seq: envelope.id(),
                        },
                        *envelope.hash(),
                    ),
                );
            }
            if consumed {
                let instance = match &r.instance {
                    InstanceKey::Thing(id) => id.clone(),
                    InstanceKey::Across => String::new(),
                };
                self.chained.insert(
                    (
                        r.rule_id.as_str().into(),
                        instance,
                        format!("{:?}", r.window),
                    ),
                    r.clone(),
                );
            }
        }
        self.head = Some(kyubi_core::ChainHead::of(&envelope));
        out.push(envelope);
        Ok(())
    }
    fn index(&mut self, model: &dyn Model) -> Result<(), Error> {
        let started = self.clock();
        let result = self.build_tables(model);
        self.phases.rebuild += self.clock().saturating_sub(started);
        result
    }
    /// The read side: answer each plan's graph questions once per context version.
    fn build_tables(&mut self, model: &dyn Model) -> Result<(), Error> {
        for snapshot in self.world.snapshots.iter() {
            for plan in &self.plans {
                let key = (snapshot.value.version.clone(), plan.definition);
                if self.world.indexed.contains(&key) {
                    continue;
                }
                let members = model.instances(&snapshot.value, &plan.kind);
                if members.len() > self.policy.instances_per_rule {
                    return Err(Error::Evidence("instance budget exceeded".into()));
                }
                let mut table =
                    crate::world::PlanTable::new(snapshot.value.version.clone(), plan.inputs.len());
                let mut shared = std::mem::take(
                    std::sync::Arc::make_mut(&mut self.world.shared_points)
                        .entry(snapshot.value.version.clone())
                        .or_default(),
                );
                for instance in &members {
                    let mut cells = Vec::with_capacity(plan.inputs.len());
                    for input in plan.inputs.values() {
                        let point = crate::world::resolve_point(
                            model,
                            &snapshot.value,
                            plan,
                            instance,
                            input,
                        );
                        if let Some(point) = &point {
                            std::sync::Arc::make_mut(&mut self.world.subscriptions)
                                .entry((snapshot.value.version.clone(), point.channel.clone()))
                                .or_default()
                                .insert((
                                    plan.id.as_str().into(),
                                    if plan.across {
                                        String::new()
                                    } else {
                                        instance.clone()
                                    },
                                ));
                        }
                        if let Some(upstream) = input.of["result"].as_str() {
                            let selector = input.of["instance"].as_str().unwrap_or("");
                            let target = if selector == "this" {
                                Some(instance.clone())
                            } else if let Some(path) = selector.strip_prefix("this.") {
                                model.thing(
                                    &snapshot.value,
                                    instance,
                                    &path.split('.').map(str::to_owned).collect::<Vec<_>>(),
                                )
                            } else {
                                None
                            };
                            let channels = self
                                .world
                                .subscriptions
                                .iter()
                                .filter(|((version, _), subscribed)| {
                                    version == &snapshot.value.version
                                        && subscribed.iter().any(|(rule, member)| {
                                            rule == upstream
                                                && (selector == "all"
                                                    || target.as_ref() == Some(member))
                                        })
                                })
                                .map(|(key, _)| key.clone())
                                .collect::<Vec<_>>();
                            for channel in channels {
                                std::sync::Arc::make_mut(&mut self.world.subscriptions)
                                    .entry(channel)
                                    .or_default()
                                    .insert((
                                        plan.id.as_str().into(),
                                        if plan.across {
                                            String::new()
                                        } else {
                                            instance.clone()
                                        },
                                    ));
                            }
                        }
                        cells.push(point.map(|point| {
                            let channel = self.world.histories.intern(&point.channel);
                            let same = shared.entry(channel).or_default();
                            let point = match same.iter().find(|p| p.as_ref() == &point) {
                                Some(shared) => shared.clone(),
                                None => {
                                    let shared = std::sync::Arc::new(point);
                                    same.push(shared.clone());
                                    shared
                                }
                            };
                            crate::world::Cell { point, channel }
                        }));
                    }
                    table.push(instance.clone(), cells);
                }
                std::sync::Arc::make_mut(&mut self.world.shared_points)
                    .insert(snapshot.value.version.clone(), shared);
                let members = std::sync::Arc::new(members);
                table.follows(members.clone());
                // The whole table is built before it is added: no evaluation sees a part.
                std::sync::Arc::make_mut(&mut self.world.tables)
                    .entry(snapshot.value.version.clone())
                    .or_default()
                    .insert(plan.definition, std::sync::Arc::new(table));
                std::sync::Arc::make_mut(&mut self.world.members)
                    .insert((snapshot.value.version.clone(), plan.kind.clone()), members);
                std::sync::Arc::make_mut(&mut self.world.indexed).insert(key);
            }
        }
        Ok(())
    }
    fn apply_tick(
        &mut self,
        tick: Tick,
        rows: BTreeMap<LogId, Vec<Envelope>>,
        model: &dyn Model,
    ) -> Result<Vec<Envelope>, Error> {
        self.phases = Phases::default();
        let started = self.clock();
        let out = self.apply_tick_timed(tick, rows, model);
        let total = self.clock().saturating_sub(started);
        let p = &mut self.phases;
        p.inputs = total.saturating_sub(p.evaluate + p.encode + p.retain + p.wake + p.rebuild);
        out
    }
    fn evaluate_all(
        &mut self,
        at: i64,
        now: i64,
        trigger: &RecordRef,
        is_tick: bool,
        model: &dyn Model,
        out: &mut Vec<Envelope>,
    ) -> Result<(), Error> {
        let started = self.clock();
        let encoded = self.phases.encode;
        let result = self.evaluate_slots(at, now, trigger, is_tick, model, out);
        let spent = self.clock().saturating_sub(started);
        self.phases.evaluate += spent.saturating_sub(self.phases.encode - encoded);
        result
    }
    fn apply_tick_timed(
        &mut self,
        tick: Tick,
        mut rows: BTreeMap<LogId, Vec<Envelope>>,
        model: &dyn Model,
    ) -> Result<Vec<Envelope>, Error> {
        RulesRecord::Tick(tick.clone()).validate()?;
        if self.now.is_some_and(|now| tick.event_time <= now) {
            return Err(Error::Order);
        }
        let requested = tick
            .positions
            .iter()
            .map(|p| (p.log.clone(), p.seq))
            .collect::<BTreeMap<_, _>>();
        for (log, seq) in &self.positions {
            if requested.get(log).is_none_or(|next| next < seq) {
                return Err(Error::Order);
            }
        }
        if rows
            .values()
            .try_fold(0usize, |n, rows| n.checked_add(rows.len()))
            .is_none_or(|n| n > self.policy.input_records_per_tick)
        {
            return Err(Error::Evidence(
                "input_records_per_tick exceeded; bookmark not advanced".into(),
            ));
        }
        let mut merged = Vec::new();
        for (log, target) in &requested {
            if !matches!(log.kind, LogKind::Raw | LogKind::Definitions) {
                return Err(Error::Order);
            }
            let mut seq = self.positions.get(log).copied().unwrap_or(0);
            let mut hash = self
                .input_heads
                .get(log)
                .copied()
                .unwrap_or_else(|| log.genesis());
            for envelope in rows.remove(log).unwrap_or_default() {
                if envelope.id().get() != seq.checked_add(1).ok_or(Error::Order)?
                    || envelope.id().get() > *target
                {
                    return Err(Error::Order);
                }
                if envelope.prev_hash() != &hash {
                    return Err(Error::Evidence(format!("input chain fork in {log}")));
                }
                if let Some(r) = crate::rules_of(envelope.record()) {
                    r.validate()?;
                    if r.log_kind() != log.kind {
                        return Err(Error::Order);
                    }
                }
                hash = *envelope.hash();
                seq = envelope.id().get();
                let envelope = kyubi_observation_contract::into_reading_view(envelope)
                    .map_err(|_| Error::Evidence("invalid folded observation".into()))?;
                merged.push((log.clone(), envelope));
            }
            if seq != *target {
                return Err(Error::Order);
            }
            self.input_heads.insert(log.clone(), hash);
        }
        if !rows.is_empty() {
            return Err(Error::Order);
        }
        // Capture settings before projecting this tick's readings. Their activation
        // boundary is still the merging tick, never their backdated proposal time.
        for (log, envelope) in &merged {
            if let Some(RulesRecord::SettingsRevision(revision)) =
                crate::rules_of(envelope.record())
            {
                if revision.site != self.site {
                    return Err(Error::Evidence("settings belong to another site".into()));
                }
                for entry in &revision.entries {
                    self.world
                        .settings
                        .entry(entry.name.clone())
                        .or_default()
                        .push(crate::world::Dated {
                            at: entry.effective_from.max(tick.event_time),
                            reference: RecordRef {
                                log: log.clone(),
                                seq: envelope.id(),
                            },
                            value: entry.value.clone(),
                        });
                }
            }
        }
        let previous_interval = self.policy.tick_interval;
        let effective = self.effective_policy(tick.event_time)?;
        let policy_changed = effective != self.policy;
        if tick.event_time.rem_euclid(effective.tick_interval) != 0
            && !(policy_changed && tick.event_time.rem_euclid(previous_interval) == 0)
        {
            return Err(Error::Order);
        }
        self.policy = effective;
        // Any metadata (context, pack, settings, definitions) or bound change wakes every slot.
        if policy_changed
            || merged
                .iter()
                .any(|(_, e)| !matches!(e.record(), Record::RawPayload(_) | Record::DataGap(_)))
        {
            self.forget();
        }
        self.index(model)?;
        // Room for as many records as the last tick sealed (bounded by the output budget),
        // so a busy tick does not regrow and copy its output many times.
        let mut out = Vec::with_capacity(
            self.phases_last_records
                .min(self.policy.output_records_per_tick),
        );
        self.emit(RulesRecord::Tick(tick.clone()), &mut out)?;
        if policy_changed {
            for plan in self.plans.clone() {
                if let Err(cause) = Plan::check(
                    std::str::from_utf8(&plan.canonical)?,
                    std::str::from_utf8(&plan.binding_canonical)?,
                    &self.pack,
                    &self.policy,
                    plan.names.clone(),
                ) {
                    self.degrade(&plan, tick.event_time, &cause.to_string(), &mut out)?;
                }
            }
        }
        if self.now.is_none() {
            self.order_graph(tick.event_time, &mut out)?;
        }
        let tick_ref = RecordRef {
            log: self.log.clone(),
            seq: out[0].id(),
        };
        let graph_changed = merged.iter().any(|(_, e)| {
            matches!(
                crate::rules_of(e.record()),
                Some(RulesRecord::RuleDefinition(_) | RulesRecord::BindingDefinition(_))
            )
        });
        self.index(model)?;
        let merged = if let Some(channels) = self.batchable(&merged) {
            self.evaluate_batch(merged, channels, tick.event_time, model, &mut out)?;
            Vec::new()
        } else {
            merged
        };
        for (log, envelope) in merged {
            if matches!(crate::rules_of(envelope.record()), Some(RulesRecord::SettingsRevision(s)) if s.site != self.site)
            {
                return Err(Error::Evidence("settings belong to another site".into()));
            }
            if let Err(cause) = self
                .world
                .apply(&log, &envelope, tick.event_time, &self.policy)
            {
                if !matches!(cause, Error::History(_)) {
                    return Err(cause);
                }
                let channel = match envelope.record() {
                    Record::RawPayload(r) => r.channel.id().to_string(),
                    Record::DataGap(g) => g.channel.to_string(),
                    _ => return Err(cause),
                };
                let affected = self
                    .world
                    .subscriptions
                    .iter()
                    .filter(|((_, c), _)| c == &channel)
                    .flat_map(|(_, members)| members.iter().map(|(rule, _)| rule.clone()))
                    .collect::<BTreeSet<_>>();
                for plan in self.plans.clone() {
                    if affected.contains(plan.id.as_str()) {
                        self.degrade(&plan, tick.event_time, &cause.to_string(), &mut out)?;
                    }
                }
                // No truncated history is ever treated as complete. The affected rules
                // remain unknown, while unrelated channels retain their own evidence.
                self.world.histories.remove(&channel);
            }
            if let Err(cause) = self.definition(envelope.record(), tick.event_time, model, &mut out)
            {
                let id = match crate::rules_of(envelope.record()) {
                    Some(RulesRecord::RuleDefinition(d)) => d.rule_id.clone(),
                    Some(RulesRecord::BindingDefinition(d)) => d.rule_id.clone(),
                    _ => return Err(cause),
                };
                // The rejected proposal is consumed, but never replaces the active definition.
                // Removing its pending pair also allows a later corrected proposal to retry.
                self.pending_definitions.remove(id.as_str());
                let instances = self
                    .slots
                    .instances(id.as_str())
                    .into_iter()
                    .map(|instance| {
                        if instance.is_empty() {
                            InstanceKey::Across
                        } else {
                            InstanceKey::Thing(instance.clone())
                        }
                    })
                    .collect::<Vec<_>>();
                for instance in if instances.is_empty() {
                    vec![InstanceKey::Across]
                } else {
                    instances
                } {
                    self.emit(
                        RulesRecord::RuleHealth(RuleHealth {
                            site: self.site.clone(),
                            rule_id: id.clone(),
                            instance,
                            state: HealthState::Refused,
                            since: tick.event_time,
                            detail: format!("refused: {cause}"),
                        }),
                        &mut out,
                    )?;
                }
            }
            // Indexes follow context and definitions; a reading or gap never changes them.
            if !matches!(
                envelope.record(),
                Record::RawPayload(_) | Record::DataGap(_)
            ) {
                self.index(model)?;
            }
            self.retain_evidence(log.clone(), envelope.clone(), tick.event_time);
            if matches!(
                envelope.record(),
                Record::RawPayload(_) | Record::DataGap(_)
            ) || <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
                &envelope.kind(),
            ) {
                let event_time = if let Record::RawPayload(raw) = envelope.record() {
                    self.world
                        .histories
                        .get(&raw.channel.id().to_string())
                        .and_then(|h| h.readings().last())
                        .map(|r| r.at)
                        .unwrap_or(tick.event_time)
                } else {
                    tick.event_time
                };
                let reference = RecordRef {
                    log,
                    seq: envelope.id(),
                };
                self.evaluate_all(
                    event_time,
                    tick.event_time,
                    &reference,
                    false,
                    model,
                    &mut out,
                )?;
            }
        }
        if graph_changed {
            self.order_graph(tick.event_time, &mut out)?;
            self.index(model)?;
        }
        self.evaluate_all(
            tick.event_time,
            tick.event_time,
            &tick_ref,
            true,
            model,
            &mut out,
        )?;
        self.positions = requested;
        self.now = Some(tick.event_time);
        let retaining = self.clock();
        let horizon = self.plans.iter().map(|p| p.horizon).max().unwrap_or(0);
        let cutoff = tick.event_time.saturating_sub(horizon);
        self.world.prune(cutoff);
        let upstreams = self
            .plans
            .iter()
            .flat_map(|p| p.inputs.values())
            .filter_map(|i| i.of["result"].as_str())
            .collect::<BTreeSet<_>>();
        self.chained
            .retain(|(rule, _, _), _| upstreams.contains(rule.as_str()));
        let mut predecessors = BTreeMap::new();
        for ((rule, instance, _), result) in &self.chained {
            if result.event_time < cutoff {
                predecessors
                    .entry((rule.clone(), instance.clone()))
                    .and_modify(|at: &mut i64| *at = (*at).max(result.event_time))
                    .or_insert(result.event_time);
            }
        }
        self.chained.retain(|(rule, instance, _), r| {
            r.event_time >= cutoff
                || predecessors.get(&(rule.clone(), instance.clone())) == Some(&r.event_time)
        });
        let current_results = self
            .chained
            .values()
            .map(|r| (r.result_key, r.revision))
            .chain(
                self.slots
                    .values()
                    .flat_map(|s| s.windows.values())
                    .filter_map(|w| w.previous.as_ref())
                    .map(|r| (r.result_key, r.revision)),
            )
            .collect::<BTreeSet<_>>();
        self.chained_refs
            .retain(|key, _| current_results.contains(key));
        if self.slots.len()
            > self
                .policy
                .instances_per_rule
                .saturating_mul(self.policy.rules)
        {
            return Err(Error::Evidence("instance state budget exceeded".into()));
        }
        // What retained evidence is still needed, by borrowed log name (no text copied).
        let mut keep = BTreeMap::<&LogId, BTreeSet<SeqId>>::new();
        for history in self.world.histories.values() {
            for r in history.readings() {
                keep.entry(&r.reference.log)
                    .or_default()
                    .insert(r.reference.seq);
            }
            for g in history.gaps() {
                keep.entry(&g.reference.log)
                    .or_default()
                    .insert(g.reference.seq);
            }
        }
        for s in self.world.snapshots.iter() {
            keep.entry(&s.reference.log)
                .or_default()
                .insert(s.reference.seq);
        }
        for p in self.world.packs.iter() {
            keep.entry(&p.reference.log)
                .or_default()
                .insert(p.reference.seq);
        }
        for s in self.world.settings.values().flatten() {
            keep.entry(&s.reference.log)
                .or_default()
                .insert(s.reference.seq);
        }
        let mut definitions = BTreeSet::new();
        let mut kept_definitions = BTreeSet::new();
        let opened: Vec<_> = self
            .retained
            .iter()
            .rev()
            .map(|(_, envelope, _)| crate::rules_of(envelope.record()))
            .collect();
        for ((log, envelope, _), opened) in self.retained.iter().rev().zip(&opened) {
            let identity = match opened {
                Some(RulesRecord::RuleDefinition(d))
                    if self
                        .plans
                        .iter()
                        .any(|p| p.id == d.rule_id && p.definition == d.def_hash) =>
                {
                    Some((d.rule_id.as_str(), false))
                }
                Some(RulesRecord::BindingDefinition(d))
                    if self
                        .plans
                        .iter()
                        .any(|p| p.id == d.rule_id && p.binding == d.def_hash) =>
                {
                    Some((d.rule_id.as_str(), true))
                }
                _ => None,
            };
            if identity.is_some_and(|id| definitions.insert(id)) {
                kept_definitions.insert((log.clone(), envelope.id()));
            }
        }
        // Owned log names (a few), so the evidence can be dropped while the sets are read.
        let keep: BTreeMap<LogId, BTreeSet<SeqId>> =
            keep.into_iter().map(|(l, k)| (l.clone(), k)).collect();
        self.drop_evidence(|l, e| {
            keep.get(l).is_some_and(|k| k.contains(&e.id()))
                || (!kept_definitions.is_empty() && kept_definitions.contains(&(l.clone(), e.id())))
        });
        // Retained evidence is checkpoint input, never an unbounded second log.
        let maximum = self
            .policy
            .rule_state_budget
            .saturating_mul(self.plans.len().max(1));
        if self.retained_bytes > maximum {
            return Err(Error::Evidence(
                "checkpoint evidence retention budget exceeded".into(),
            ));
        }
        self.phases.retain = self.clock().saturating_sub(retaining);
        if tick.event_time.rem_euclid(self.checkpoint_every()) == 0 {
            let started = self.clock();
            let encoded = self.phases.encode;
            self.checkpoint(&mut out)?;
            let spent = self.clock().saturating_sub(started);
            self.phases.encode += spent.saturating_sub(self.phases.encode - encoded);
        }
        let waking = self.clock();
        self.schedule_idle();
        self.phases.wake = self.clock().saturating_sub(waking);
        self.phases_last_records = out.len();
        Ok(out)
    }
    /// How often a checkpoint is sealed: the policy's interval, or with no rule (a checkpoint of
    /// a few hundred bytes) every ten ticks, so a restart replays seconds, not the interval
    /// (audit N11). It depends only on the engine's state, so a replay seals the same records.
    fn checkpoint_every(&self) -> i64 {
        if self.plans.is_empty() {
            self.policy
                .tick_interval
                .saturating_mul(10)
                .clamp(1, self.policy.checkpoint_interval.max(1))
        } else {
            self.policy.checkpoint_interval
        }
    }
    fn schedule_idle(&mut self) {
        let Some(now) = self.now else {
            self.next_wake = None;
            return;
        };
        // Fixed window endpoints cannot change without new evidence. Clock-sensitive
        // triggers use the full path; captured future metadata and health deadlines wake it.
        if self.plans.iter().any(|p| {
            p.windows.is_empty()
                || p.triggers
                    .iter()
                    .any(|t| !matches!(t, Trigger::Every(_) | Trigger::Change(_, _)))
        }) {
            self.next_wake = None;
            return;
        }
        let next_boundary = |interval: i64| {
            now.div_euclid(interval)
                .checked_add(1)
                .and_then(|n| n.checked_mul(interval))
                .unwrap_or(i64::MAX)
        };
        let mut wake = next_boundary(self.checkpoint_every());
        for plan in &self.plans {
            for w in plan.windows.values() {
                wake = wake.min(next_boundary(w.interval));
            }
            for trigger in &plan.triggers {
                if let Trigger::Every(interval) = trigger {
                    wake = wake.min(next_boundary(*interval));
                }
            }
        }
        let plans = self
            .plans
            .iter()
            .map(|p| (p.id.as_str(), p.late))
            .collect::<BTreeMap<_, _>>();
        for (rule, _, slot) in self.slots.iter() {
            if let Some(late) = plans.get(rule).copied() {
                for pending in slot.windows.values() {
                    let close = pending.end.saturating_add(late);
                    if close > now {
                        wake = wake.min(close);
                    }
                }
            }
            if !slot.health
                && let Some(since) = slot.unavailable
            {
                let due = since.saturating_add(self.policy.unavailable_after);
                if due > now {
                    wake = wake.min(due);
                }
            }
        }
        for at in self
            .world
            .snapshots
            .iter()
            .map(|s| s.at)
            .chain(self.world.packs.iter().map(|s| s.at))
            .chain(self.world.settings.values().flatten().map(|s| s.at))
        {
            if at > now {
                wake = wake.min(at);
            }
        }
        self.next_wake = Some(wake);
    }
    fn evaluate_slots(
        &mut self,
        at: i64,
        now: i64,
        trigger: &RecordRef,
        is_tick: bool,
        model: &dyn Model,
        out: &mut Vec<Envelope>,
    ) -> Result<(), Error> {
        // The context in force, held by its own handle so slot rows can be written meanwhile.
        let snapshots = self.world.snapshots.clone();
        let Some(snapshot) = snapshots.iter().filter(|r| r.at <= at).max_by_key(|r| r.at) else {
            return Ok(());
        };
        let version = snapshot.value.version.clone();
        let affected = self
            .retained
            .last()
            .filter(|(log, envelope, _)| {
                !is_tick && log == &trigger.log && envelope.id() == trigger.seq
            })
            .and_then(|(_, envelope, _)| match envelope.record() {
                Record::RawPayload(r) => Some(r.channel.id().to_string()),
                Record::DataGap(g) => Some(g.channel.to_string()),
                _ => None,
            });
        let repeat = affected
            .as_ref()
            .and_then(|channel| self.repeat(channel, trigger));
        // Next context, pack or setting effective after a repeated reading: a sleeping slot
        // extended by the repeat must still wake for it.
        let metadata_after = |world: &World, after: i64| {
            world
                .snapshots
                .iter()
                .map(|s| s.at)
                .chain(world.packs.iter().map(|s| s.at))
                .chain(world.settings.values().flatten().map(|s| s.at))
                .filter(|at| *at > after)
                .min()
                .unwrap_or(i64::MAX)
        };
        let repeat_metadata = repeat.as_ref().map(|r| metadata_after(&self.world, r.at));
        // A reading wakes only the slots subscribed to its channel (inputs index); every
        // other trigger visits each plan's members. Plans keep their dependency order.
        let mut lanes = Vec::new();
        if let Some(channel) = &affected {
            let Some(targets) = self.wakes(&version, channel) else {
                return Ok(());
            };
            let mut start = 0;
            while start < targets.len() {
                let index = targets[start].plan;
                let end = start
                    + targets[start..]
                        .iter()
                        .take_while(|t| t.plan == index)
                        .count();
                let plan = self.plans[index as usize].clone();
                let group = &targets[start..end];
                start = end;
                if self.skipped(plan.id.as_str()) {
                    continue;
                }
                if group.len() > self.policy.instances_per_rule {
                    return Err(Error::Evidence(format!(
                        "{} instance budget exceeded",
                        plan.id.as_str()
                    )));
                }
                let rule = self.slots.rule(plan.id.as_str());
                let repeated = repeat.as_ref().map(|r| (r.at, r.since, r.later));
                let metadata = repeat_metadata.unwrap_or(i64::MAX);
                let visits = if plan.across {
                    let slot = self.slots.rows(rule).id("");
                    vec![(slot, None)]
                } else {
                    let mut visits = Vec::new();
                    for t in group {
                        if !self.stays_asleep(&plan, rule, t.slot, at, false, repeated, metadata) {
                            visits.push((t.slot, t.row));
                        }
                    }
                    visits
                };
                let table = self.world.table(&version, &plan).cloned();
                lanes.push(self.lane(
                    plan,
                    rule,
                    table,
                    false,
                    visits.into_iter().map(|(slot, row)| Visit {
                        key: 0,
                        at,
                        trigger,
                        slot,
                        row,
                        repeat: repeat.as_ref().map(|r| (r.at, r.since, r.later)),
                        metadata: repeat_metadata.unwrap_or(i64::MAX),
                    }),
                ));
            }
        } else {
            for index in 0..self.plans.len() {
                let plan = self.plans[index].clone();
                if self.skipped(plan.id.as_str()) {
                    continue;
                }
                let bind = self.bind(index, &version, &snapshot.value, model);
                if bind.members.len() > self.policy.instances_per_rule {
                    return Err(Error::Evidence(format!(
                        "{} instance budget exceeded",
                        plan.id.as_str()
                    )));
                }
                let visits: Vec<(u32, Option<u32>)> = if plan.across {
                    if bind.members.is_empty() {
                        Vec::new()
                    } else {
                        vec![(self.slots.rows(bind.rule).id(""), None)]
                    }
                } else {
                    let aligned = bind.table.is_some();
                    let mut visits = Vec::new();
                    for (i, slot) in bind.slots.iter().enumerate() {
                        if is_tick && self.stays_asleep(&plan, bind.rule, *slot, at, true, None, 0)
                        {
                            continue;
                        }
                        visits.push((*slot, aligned.then(|| u32::try_from(i).unwrap_or(u32::MAX))));
                    }
                    visits
                };
                lanes.push(self.lane(
                    plan,
                    bind.rule,
                    bind.table.clone(),
                    is_tick,
                    visits.into_iter().map(|(slot, row)| Visit {
                        key: 0,
                        at,
                        trigger,
                        slot,
                        row,
                        repeat: None,
                        metadata: i64::MAX,
                    }),
                ));
            }
        }
        // Independent rules of one tick pass (neither reading nor feeding another rule's
        // result) run together on the configured workers; their records are sealed in rule
        // order afterwards, so the output is byte-identical to the serial pass.
        let independent = |engine: &Self, plan: &Plan| {
            !engine.consumers.contains(plan.id.as_str())
                && plan.inputs.values().all(|i| i.of.get("result").is_none())
        };
        let parallel = is_tick && self.policy.evaluation_workers > 1;
        let mut lanes = lanes.into_iter().peekable();
        while let Some(lane) = lanes.next() {
            let mut group = vec![lane];
            if parallel && independent(self, &group[0].plan) {
                while let Some(next) = lanes.next_if(|l| independent(self, &l.plan)) {
                    group.push(next);
                }
            }
            self.run_lanes(group, now, model, out)?;
        }
        Ok(())
    }
    /// Settle a sleeping slot before building its visit, exactly as the lane would: `true`
    /// when it stays asleep (a tick before its due time, or a reading that repeats its held
    /// value, the sleep then extended), so no visit is needed. Rules whose extension needs a
    /// full wake-up computation (several inputs) are left to the lane.
    #[expect(
        clippy::too_many_arguments,
        reason = "the lane's sleep test, by its parts"
    )]
    fn stays_asleep(
        &mut self,
        plan: &Plan,
        rule: usize,
        slot: u32,
        at: i64,
        is_tick: bool,
        repeat: Option<(i64, i64, i64)>,
        metadata: i64,
    ) -> bool {
        settle(
            self.slots.rows(rule),
            Sleep::of(plan),
            slot,
            at,
            is_tick,
            repeat,
            metadata,
        )
    }
    /// A lane for one rule: its slot rows taken out of the engine until `run_lanes`.
    fn lane<'w>(
        &mut self,
        plan: std::sync::Arc<Plan>,
        rule: usize,
        table: Option<std::sync::Arc<crate::world::PlanTable>>,
        is_tick: bool,
        visits: impl Iterator<Item = Visit<'w>>,
    ) -> Lane<'w> {
        Lane {
            sleeps: can_sleep(&plan),
            plan,
            rule,
            rows: self.slots.take_rule(rule),
            table,
            is_tick,
            generation: self.slots.generation(),
            visits: visits.collect(),
            records: Vec::new(),
            visited: 0,
            error: None,
        }
    }
    /// Run lanes (together on the workers when more than one), give their rows back and
    /// seal their records in lane order, then visit order.
    fn run_lanes(
        &mut self,
        mut lanes: Vec<Lane<'_>>,
        now: i64,
        model: &dyn Model,
        out: &mut Vec<Envelope>,
    ) -> Result<(), Error> {
        {
            let ctx = self.ctx();
            if lanes.len() == 1 {
                lanes[0].run(&ctx, now, model);
            } else {
                let workers = self.policy.evaluation_workers.min(lanes.len()).max(1);
                let size = lanes.len().div_ceil(workers);
                std::thread::scope(|scope| {
                    for part in lanes.chunks_mut(size) {
                        let ctx = &ctx;
                        scope.spawn(move || {
                            for lane in part {
                                lane.run(ctx, now, model);
                            }
                        });
                    }
                });
            }
        }
        let mut failure = None;
        let mut sealed = Vec::with_capacity(lanes.len());
        for lane in lanes {
            self.slots.put_rule(lane.rule, lane.rows);
            self.phases.slots += lane.visited;
            if failure.is_none() {
                failure = lane.error;
            }
            sealed.push(lane.records);
        }
        if let Some(error) = failure {
            return Err(error);
        }
        for (_, records) in sealed.into_iter().flatten() {
            self.seal_all(records, out)?;
        }
        Ok(())
    }
    /// Forget every derived lookup and wake every slot (metadata, plans or numbering changed).
    pub(crate) fn forget(&mut self) {
        self.derived = Derived::default();
        self.slots.wake_all();
    }
    fn derived_current(&mut self) {
        let current = self
            .plans
            .iter()
            .map(|p| std::sync::Arc::as_ptr(p) as usize)
            .collect::<Vec<_>>();
        if current != self.derived.plans {
            self.forget();
            self.derived.binds = vec![None; current.len()];
            self.derived.plans = current;
        }
    }
    /// A plan's members as slot rows for a context version (built once per version).
    fn bind(
        &mut self,
        index: usize,
        version: &str,
        snapshot: &kyubi_context_contract::context_rows::Snapshot,
        model: &dyn Model,
    ) -> Bind {
        self.derived_current();
        if let Some(Some(bind)) = self.derived.binds.get(index)
            && bind.version == version
        {
            return bind.clone();
        }
        let plan = self.plans[index].clone();
        let members = self
            .world
            .members
            .get(&(version.to_owned(), plan.kind.clone()))
            .cloned()
            .unwrap_or_else(|| std::sync::Arc::new(model.instances(snapshot, &plan.kind)));
        let rule = self.slots.rule(plan.id.as_str());
        let rows = self.slots.rows(rule);
        let slots = members.iter().map(|m| rows.id(m)).collect::<Vec<_>>();
        let table = self
            .world
            .table(version, &plan)
            .filter(|t| t.aligned(&members))
            .cloned();
        let bind = Bind {
            version: version.to_owned(),
            rule,
            members,
            slots: slots.into(),
            table,
        };
        self.derived.binds[index] = Some(bind.clone());
        bind
    }
    /// The slots a reading on `channel` wakes, in plan order (built once per channel).
    fn wakes(&mut self, version: &str, channel: &str) -> Option<std::sync::Arc<[Target]>> {
        self.derived_current();
        let id = self.world.histories.id(channel)? as usize;
        if let Some(Some(targets)) = self.derived.wakes.get(version).and_then(|w| w.get(id)) {
            return Some(targets.clone());
        }
        let subscriptions = self.world.subscriptions.clone();
        let set = subscriptions.get(&(version.to_owned(), channel.to_owned()))?;
        let order = self.plan_order();
        let mut targets = Vec::with_capacity(set.len());
        for (rule, instance) in set {
            let Some(index) = order.get(rule.as_str()).copied() else {
                continue;
            };
            let plan = self.plans[index].clone();
            let row = self
                .world
                .table(version, &plan)
                .and_then(|t| t.rows.get(instance).copied());
            let rule = self.slots.rule(rule);
            let slot = self.slots.rows(rule).id(instance);
            targets.push(Target {
                plan: u32::try_from(index).unwrap_or(u32::MAX),
                slot,
                row,
            });
        }
        targets.sort_by_key(|t| t.plan);
        let targets: std::sync::Arc<[Target]> = targets.into();
        let wakes = self.derived.wakes.entry(version.to_owned()).or_default();
        if wakes.len() <= id {
            wakes.resize(id + 1, None);
        }
        wakes[id] = Some(targets.clone());
        Some(targets)
    }
    /// Whether this tick's readings can be evaluated together on the workers with the same
    /// result as one after another: only ordinary readings, each channel once, no history at
    /// its bound, and every rule they wake reads one input of its own (so no visit can see
    /// another reading of the tick).
    /// Returns each reading's channel name, in merged order, when batchable.
    fn batchable(&self, merged: &[(LogId, Envelope)]) -> Option<Vec<String>> {
        // One captured context at a time keeps every reading on the same members.
        if self.policy.evaluation_workers < 2 || merged.len() < 2 || self.world.snapshots.len() > 1
        {
            return None;
        }
        let mut names = Vec::with_capacity(merged.len());
        for (_, envelope) in merged {
            let Record::RawPayload(raw) = envelope.record() else {
                return None;
            };
            if raw.late.is_some() {
                return None;
            }
            let channel = raw.channel.id().to_string();
            let used = self
                .world
                .histories
                .get(&channel)
                .map_or(0, |h| h.readings().len() + h.gaps().len());
            if used.saturating_add(1) >= self.policy.samples_per_rule {
                return None;
            }
            names.push(channel);
        }
        let mut distinct = names.iter().map(String::as_str).collect::<Vec<_>>();
        distinct.sort_unstable();
        if distinct.windows(2).any(|w| w[0] == w[1]) {
            return None;
        }
        let single = self.plans.iter().all(|plan| {
            self.skipped(plan.id.as_str())
                || (plan.inputs.len() == 1
                    && !plan.across
                    && plan.selector.is_none()
                    && !self.consumers.contains(plan.id.as_str())
                    && plan.inputs.values().all(|i| i.of.get("result").is_none()))
        });
        single.then_some(names)
    }
    /// Merge every reading of the tick, then evaluate the slots each one wakes on the
    /// workers (one rule per job) and seal in reading order, then rule order.
    fn evaluate_batch(
        &mut self,
        merged: Vec<(LogId, Envelope)>,
        channels: Vec<String>,
        now: i64,
        model: &dyn Model,
        out: &mut Vec<Envelope>,
    ) -> Result<(), Error> {
        let mut readings = Vec::with_capacity(merged.len());
        for ((log, envelope), channel) in merged.into_iter().zip(channels) {
            self.world.apply(&log, &envelope, now, &self.policy)?;
            let reference = RecordRef {
                log: log.clone(),
                seq: envelope.id(),
            };
            self.retain_evidence(log, envelope, now);
            readings.push((channel, reference));
        }
        let started = self.clock();
        let encoded = self.phases.encode;
        let result = self.evaluate_readings(&readings, now, model, out);
        let spent = self.clock().saturating_sub(started);
        self.phases.evaluate += spent.saturating_sub(self.phases.encode - encoded);
        result
    }
    fn evaluate_readings(
        &mut self,
        readings: &[(String, RecordRef)],
        now: i64,
        model: &dyn Model,
        out: &mut Vec<Envelope>,
    ) -> Result<(), Error> {
        // Every reading's wake list first: they number slots, which lanes then take out.
        let mut woken = Vec::with_capacity(readings.len());
        for (k, (channel, reference)) in readings.iter().enumerate() {
            let at = self
                .world
                .histories
                .get(channel)
                .and_then(|h| h.readings().last())
                .map(|r| r.at)
                .unwrap_or(now);
            let Some(snapshot) = self.world.snapshot(at) else {
                continue;
            };
            let version = snapshot.value.version.clone();
            let Some(targets) = self.wakes(&version, channel) else {
                continue;
            };
            let repeat = self
                .repeat(channel, reference)
                .map(|r| (r.at, r.since, r.later));
            let metadata = repeat.map_or(i64::MAX, |(at, _, _)| {
                self.world
                    .snapshots
                    .iter()
                    .map(|s| s.at)
                    .chain(self.world.packs.iter().map(|s| s.at))
                    .chain(self.world.settings.values().flatten().map(|s| s.at))
                    .filter(|t| *t > at)
                    .min()
                    .unwrap_or(i64::MAX)
            });
            woken.push((k, at, reference, version, targets, repeat, metadata));
        }
        // Per rule, worked out once for the whole batch: blocked or not, and its sleep test.
        let blocked = self
            .plans
            .iter()
            .map(|p| self.skipped(p.id.as_str()))
            .collect::<Vec<_>>();
        let sleep = self.plans.iter().map(|p| Sleep::of(p)).collect::<Vec<_>>();
        let mut lanes: Vec<Option<Lane<'_>>> = (0..self.plans.len()).map(|_| None).collect();
        for (k, at, reference, version, targets, repeat, metadata) in &woken {
            let mut start = 0;
            while start < targets.len() {
                let index = targets[start].plan;
                let end = start
                    + targets[start..]
                        .iter()
                        .take_while(|t| t.plan == index)
                        .count();
                let group = &targets[start..end];
                start = end;
                let position = index as usize;
                if blocked[position] {
                    continue;
                }
                if group.len() > self.policy.instances_per_rule {
                    return Err(Error::Evidence(format!(
                        "{} instance budget exceeded",
                        self.plans[position].id.as_str()
                    )));
                }
                if lanes[position].is_none() {
                    let plan = self.plans[position].clone();
                    let rule = self.slots.rule(plan.id.as_str());
                    let table = self.world.table(version, &plan).cloned();
                    lanes[position] = Some(self.lane(plan, rule, table, false, std::iter::empty()));
                }
                let Some(lane) = lanes[position].as_mut() else {
                    continue;
                };
                let mut awake = Vec::with_capacity(group.len());
                for t in group {
                    if !settle(
                        &mut lane.rows,
                        sleep[position],
                        t.slot,
                        *at,
                        false,
                        *repeat,
                        *metadata,
                    ) {
                        awake.push(*t);
                    }
                }
                lane.visits.extend(awake.iter().map(|t| Visit {
                    key: *k,
                    at: *at,
                    trigger: reference,
                    slot: t.slot,
                    row: t.row,
                    repeat: *repeat,
                    metadata: *metadata,
                }));
            }
        }
        let mut lanes = lanes.into_iter().flatten().collect::<Vec<_>>();
        {
            let ctx = self.ctx();
            let workers = self.policy.evaluation_workers.min(lanes.len()).max(1);
            let size = lanes.len().div_ceil(workers).max(1);
            std::thread::scope(|scope| {
                for part in lanes.chunks_mut(size) {
                    let ctx = &ctx;
                    scope.spawn(move || {
                        for lane in part {
                            lane.run(ctx, now, model);
                        }
                    });
                }
            });
        }
        let mut failure = None;
        let mut by_reading = vec![Vec::new(); readings.len()];
        for lane in lanes {
            self.slots.put_rule(lane.rule, lane.rows);
            self.phases.slots += lane.visited;
            if failure.is_none() {
                failure = lane.error;
            }
            for (k, records) in lane.records {
                by_reading[k].push(records);
            }
        }
        if let Some(error) = failure {
            return Err(error);
        }
        for records in by_reading.into_iter().flatten() {
            self.seal_all(records, out)?;
        }
        Ok(())
    }
    /// Whether the reading `trigger` on `channel` repeats the value held before it.
    fn repeat(&self, channel: &str, trigger: &RecordRef) -> Option<Repeat> {
        let history = self.world.histories.get(channel)?;
        let (latest, earlier) = history.readings().split_last()?;
        if latest.reference != *trigger || latest.backfill || !history.gaps().is_empty() {
            return None;
        }
        let previous = earlier.iter().max_by_key(|r| (r.at, r.order))?;
        let metadata = self
            .world
            .snapshots
            .iter()
            .map(|s| s.at)
            .chain(self.world.packs.iter().map(|s| s.at))
            .any(|at| at > previous.at && at <= latest.at);
        (latest.at >= previous.at
            && !previous.backfill
            && latest.value == previous.value
            && !metadata)
            .then_some(Repeat {
                at: latest.at,
                since: previous.at,
                later: earlier
                    .iter()
                    .map(|r| r.at)
                    .filter(|at| *at > latest.at)
                    .min()
                    .unwrap_or(i64::MAX),
            })
    }
    /// A rule not evaluated now: blocked by its dependencies, or paused by a person.
    fn skipped(&self, id: &str) -> bool {
        self.blocked.contains(id) || self.paused.contains(id)
    }
    fn definition(
        &mut self,
        record: &Record,
        now: i64,
        model: &dyn Model,
        out: &mut Vec<Envelope>,
    ) -> Result<(), Error> {
        let opened = crate::rules_of(record);
        if let Some(RulesRecord::RuleRunState(state)) = &opened {
            if state.paused {
                self.paused.insert(state.rule_id.as_str().to_owned());
            } else {
                self.paused.remove(state.rule_id.as_str());
            }
            return Ok(());
        }
        let (id, rule, binding) = match &opened {
            Some(RulesRecord::RuleDefinition(r)) => {
                (r.rule_id.as_str(), Some(r.canonical.0.as_slice()), None)
            }
            Some(RulesRecord::BindingDefinition(b)) if b.site == self.site => {
                (b.rule_id.as_str(), None, Some(b.canonical.0.as_slice()))
            }
            _ => return Ok(()),
        };
        let index = self.plans.iter().position(|p| p.id.as_str() == id);
        let old = index.map(|i| self.plans[i].clone());
        if !self.pending_definitions.contains_key(id)
            && self.pending_definitions.len() >= self.policy.rules
        {
            return Err(Error::Evidence("definition count budget exceeded".into()));
        }
        let pair = self
            .pending_definitions
            .entry(id.into())
            .or_insert_with(|| {
                old.as_ref()
                    .map(|p| (Some(p.canonical.clone()), Some(p.binding_canonical.clone())))
                    .unwrap_or_default()
            });
        if let Some(rule) = rule {
            pair.0 = Some(rule.to_vec());
        }
        if let Some(binding) = binding {
            pair.1 = Some(binding.to_vec());
        }
        let (Some(rule), Some(binding)) = pair else {
            return Ok(());
        };
        let rule = std::str::from_utf8(rule)?;
        let binding = std::str::from_utf8(binding)?;
        let pack = self.world.pack(now).map(|p| &p.value).unwrap_or(&self.pack);
        let mut names = old.as_ref().map(|p| p.names.clone()).unwrap_or_default();
        for (name, values) in &self.world.settings {
            if let Some(value) = values.last() {
                names.insert(format!("settings.{name}"), plan::value_type(&value.value));
            }
        }
        for attributes in pack.attribute_units.values() {
            for (name, unit) in attributes {
                names
                    .entry(format!("this.{name}"))
                    .or_insert_with(|| kyubi_expr::evaluate::Type::Number(unit.clone()));
            }
        }
        for (name, kind) in plan::thing_names() {
            names.entry(name).or_insert(kind);
        }
        let new = Plan::check(rule, binding, pack, &self.policy, names)?;
        if new.id.as_str() != id {
            return Err(Error::Evidence(
                "definition identity differs from its canonical body".into(),
            ));
        }
        if let Some(RulesRecord::RuleDefinition(definition)) = &opened
            && new.version != definition.version
        {
            return Err(Error::Evidence(
                "definition version differs from its canonical body".into(),
            ));
        }
        if new.site != self.site {
            return Err(Error::Evidence("binding belongs to another site".into()));
        }
        let Some(old) = old else {
            if self.plans.len() >= self.policy.rules {
                return Err(plan::Error::Policy("rules").into());
            }
            self.plans.push(std::sync::Arc::new(new));

            return Ok(());
        };
        let index = index.ok_or_else(|| Error::Evidence("missing admitted plan".into()))?;
        if new.definition == old.definition && new.binding == old.binding {
            return Ok(());
        }
        if new.carry_over
            && (new.inputs != old.inputs
                || new.windows != old.windows
                || new.kind != old.kind
                || new.across != old.across)
        {
            return Err(Error::Evidence(
                "carry_over requires unchanged inputs, windows and scope".into(),
            ));
        }
        let old_names = old.actions.iter().map(|a| &a.name).collect::<BTreeSet<_>>();
        let new_names = new.actions.iter().map(|a| &a.name).collect::<BTreeSet<_>>();
        if (old_names != new_names || old.result_kind != new.result_kind)
            && self.slots.of(id).any(|(_, slot)| slot.incident.is_some())
        {
            return Err(Error::Evidence(
                "action renames refused while an incident is open".into(),
            ));
        }
        for instance in self.slots.instances(id) {
            let key = (id.to_owned(), instance);
            let Some(slot) = self.slots.get_mut(&key.0, &key.1) else {
                continue;
            };
            let mut slot = std::mem::take(slot);
            let mut cost = self.policy.expression_cost;
            let previous_windows = std::mem::take(&mut slot.windows);
            for (result_key, pending) in &previous_windows {
                let mut result = self.ctx().result(
                    &old,
                    &key.1,
                    pending,
                    *result_key,
                    true,
                    model,
                    &mut cost,
                )?;
                if pending.end > now {
                    result.complete = false;
                    result.value = Value::Unknown;
                    if result.truth != ResultTruth::NotFlag {
                        result.truth = ResultTruth::Unknown;
                    }
                }
                self.emit(RulesRecord::RuleResult(result.clone()), out)?;
                slot.last = Some(Last::of(&result));
                let mut records = Vec::new();
                self.ctx()
                    .incident(&old, &mut slot, &result, now, &mut records)?;
                self.seal_all(records, out)?;
            }
            self.health(
                &old,
                &key.1,
                HealthState::Ok,
                now,
                "open windows closed by edit; incident and cooldown retained",
                out,
            )?;
            if new.carry_over {
                for (_, mut pending) in previous_windows {
                    let instance = instance_key(&new, &key.1);
                    let episode = Episode {
                        binding: BindingId {
                            site: self.site.clone(),
                            rule: new.id.clone(),
                        },
                        instance,
                        window: pending.window.clone(),
                    };
                    let result_key = episode.result_key(&new.definition, &new.binding);
                    pending.previous = None;
                    slot.windows.insert(result_key, pending);
                }
            }
            if !new.carry_over || new.triggers != old.triggers {
                slot.last_values.clear();
                slot.edges.clear();
                slot.last_every.clear();
            }
            slot.closed_until = None;
            self.slots.put(&key.0, &key.1, slot);
        }
        std::sync::Arc::make_mut(&mut self.world.indexed).clear();
        std::sync::Arc::make_mut(&mut self.world.tables).clear();
        std::sync::Arc::make_mut(&mut self.world.shared_points).clear();
        std::sync::Arc::make_mut(&mut self.world.subscriptions).clear();
        self.plans[index] = std::sync::Arc::new(new);
        Ok(())
    }
    fn degrade(
        &mut self,
        plan: &Plan,
        now: i64,
        cause: &str,
        out: &mut Vec<Envelope>,
    ) -> Result<(), Error> {
        if self.degraded.contains_key(plan.id.as_str()) {
            return Ok(());
        }
        self.forget();
        self.degraded.insert(plan.id.as_str().into(), cause.into());
        let instances = self.slots.instances(plan.id.as_str());
        for instance in if instances.is_empty() {
            vec![String::new()]
        } else {
            instances
        } {
            self.emit(
                RulesRecord::RuleHealth(RuleHealth {
                    site: self.site.clone(),
                    rule_id: plan.id.clone(),
                    instance: if instance.is_empty() {
                        InstanceKey::Across
                    } else {
                        instance_key(plan, &instance)
                    },
                    state: HealthState::InputsUnavailable,
                    since: now,
                    detail: format!("state unknown: {cause}"),
                }),
                out,
            )?;
        }
        Ok(())
    }
    fn order_graph(&mut self, now: i64, out: &mut Vec<Envelope>) -> Result<(), Error> {
        self.forget();
        let plans = self
            .plans
            .iter()
            .map(|p| p.as_ref().clone())
            .collect::<Vec<_>>();
        let mut order = plan::ready(&plans, &self.policy);
        let blocked = plans
            .iter()
            .enumerate()
            .filter(|(i, _)| !order.contains(i))
            .map(|(_, p)| p.id.as_str().to_owned())
            .collect::<BTreeSet<_>>();
        let cycles = plan::cyclic(&plans);
        for p in &plans {
            if (cycles.contains(p.id.as_str()) && !self.refused_cycles.contains(p.id.as_str()))
                || (blocked.contains(p.id.as_str()) && !self.blocked.contains(p.id.as_str()))
            {
                self.health(
                    p,
                    "",
                    if cycles.contains(p.id.as_str()) {
                        HealthState::Refused
                    } else {
                        HealthState::InputsUnavailable
                    },
                    now,
                    if cycles.contains(p.id.as_str()) {
                        "refused: cyclic rule dependency"
                    } else {
                        "inputs unavailable: missing or refused rule dependency"
                    },
                    out,
                )?;
            } else if self.blocked.contains(p.id.as_str()) && !blocked.contains(p.id.as_str()) {
                self.health(
                    p,
                    "",
                    HealthState::Ok,
                    now,
                    "rule dependencies available",
                    out,
                )?;
            }
        }
        order.extend((0..plans.len()).filter(|i| blocked.contains(plans[*i].id.as_str())));
        self.plans = order.into_iter().map(|i| self.plans[i].clone()).collect();
        self.blocked = blocked;
        self.refused_cycles = cycles;
        self.consumers = consumers(&self.plans);
        std::sync::Arc::make_mut(&mut self.world.indexed).clear();
        Ok(())
    }
}
/// A thing's row in its plan's read table, when one answers.
type Row<'a> = Option<(&'a crate::world::PlanTable, u32)>;
/// Everything one slot visit reads. Workers share it; a visit writes only its own slot
/// and the unsealed records it returns, which the engine seals in a fixed order.
pub(crate) struct Ctx<'a> {
    site: &'a SiteId,
    policy: &'a Policy,
    pack: &'a Pack,
    world: &'a World,
    chained: &'a BTreeMap<(String, String, String), RuleResult>,
    chained_refs: &'a BTreeMap<(Hash32, u32), (RecordRef, Hash32)>,
    consumers: &'a BTreeSet<String>,
    degraded: &'a BTreeMap<String, String>,
    intent_policy: Hash32,
}
impl Ctx<'_> {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "visits share the sealing call shape; sealing itself is the engine's"
    )]
    fn emit(&self, record: RulesRecord, out: &mut Vec<RulesRecord>) -> Result<(), Error> {
        out.push(record);
        Ok(())
    }
    /// Visit one slot: triggers, windows, results, incidents and availability. Returns
    /// `None` when its selector excludes it, else whether a trigger fired and, when no window
    /// was pending, the availability it settled on.
    #[expect(
        clippy::too_many_arguments,
        reason = "one visit reads the trigger, its time and the pass it belongs to"
    )]
    fn visit(
        &self,
        plan: &Plan,
        instance: &str,
        row: Row<'_>,
        slot: &mut Slot,
        at: i64,
        now: i64,
        trigger: &RecordRef,
        is_tick: bool,
        model: &dyn Model,
        out: &mut Vec<RulesRecord>,
    ) -> Result<Option<(bool, Option<bool>)>, Error> {
        let mut cost = self.policy.expression_cost;
        let mut settled = None;
        let pack = self.world.pack(at).map(|p| &p.value).unwrap_or(self.pack);
        let view = InstanceView {
            world: self.world,
            plan,
            model,
            instance: instance.into(),
            pack,
            chained: self.chained,
            window: None,
            chained_refs: self.chained_refs,
            row,
        };
        if let Some(selector) = &plan.selector
            && !plan.across
            && eval(selector, plan, &view, pack, at, &mut cost)?.truth() != Truth::True
        {
            return Ok(None);
        }
        let fired = !self.degraded.contains_key(plan.id.as_str())
            && triggers(plan, &view, pack, slot, at, is_tick, &mut cost)?;
        if !is_tick && !plan.windows.is_empty() {
            for window in plan.windows.values() {
                let mut end = at
                    .div_euclid(window.interval)
                    .saturating_mul(window.interval);
                if end < at {
                    end = end.saturating_add(window.interval);
                }
                while end <= at.saturating_add(window.span)
                    && slot.closed_until.is_some_and(|closed| end <= closed)
                {
                    self.emit(
                        RulesRecord::RuleSkip(RuleSkip {
                            site: self.site.clone(),
                            rule_id: plan.id.clone(),
                            rule_def: plan.definition,
                            instance: instance_key(plan, instance),
                            window: WindowKey::Span(end.saturating_sub(window.span), end),
                            reading: trigger.clone(),
                            reason: SkipReason::AfterClose,
                        }),
                        out,
                    )?;
                    let Some(next) = end.checked_add(window.interval) else {
                        break;
                    };
                    end = next;
                }
            }
        }
        if fired || (is_tick && !plan.windows.is_empty()) {
            let windows = if plan.windows.is_empty() {
                vec![(WindowKey::Trigger(trigger.clone()), at)]
            } else {
                plan.windows
                    .values()
                    .map(|w| {
                        let end = if is_tick {
                            at.div_euclid(w.interval) * w.interval
                        } else {
                            at.div_euclid(w.interval)
                                .saturating_add(1)
                                .saturating_mul(w.interval)
                        };
                        (WindowKey::Span(end.saturating_sub(w.span), end), end)
                    })
                    .collect()
            };
            for (window, end) in windows {
                if slot.closed_until.is_some_and(|closed| end <= closed) {
                    continue;
                }
                let episode = Episode {
                    binding: BindingId {
                        site: self.site.clone(),
                        rule: plan.id.clone(),
                    },
                    instance: instance_key(plan, instance),
                    window: window.clone(),
                };
                slot.windows.or_insert_with(
                    episode.result_key(&plan.definition, &plan.binding),
                    || Pending {
                        window,
                        end,
                        previous: None,
                    },
                );
            }
        }
        if slot.windows.len() > self.policy.windows_per_instance {
            return Err(Error::Evidence("provisional window budget exceeded".into()));
        }
        let had_pending = !slot.windows.is_empty();
        let mut keys = slot.windows.keys().copied().collect::<Vec<_>>();
        keys.sort_by_key(|key| slot.windows.get(key).map(|w| (w.end, *key)));
        for key in keys {
            let Some(mut pending) = slot.windows.remove(&key) else {
                continue;
            };
            let upstream_final = InstanceView {
                world: self.world,
                plan,
                model,
                instance: instance.into(),
                pack: self.pack,
                chained: self.chained,
                window: Some(&pending.window),
                chained_refs: self.chained_refs,
                row,
            }
            .upstream_final(pending.end, &mut cost)?;
            let final_result =
                is_tick && now >= pending.end.saturating_add(plan.late) && upstream_final;
            let mut outcome = self.outcome(plan, instance, row, &pending, model, &mut cost)?;
            if self.degraded.contains_key(plan.id.as_str())
                || plan.triggers.iter().enumerate().any(|(i, t)| {
                    matches!(t, Trigger::Hysteresis(_, _))
                        && slot.edges.get(&i) == Some(&Truth::Unknown)
                })
            {
                outcome.complete = false;
                outcome.value = Value::Unknown;
                if outcome.truth != ResultTruth::NotFlag {
                    outcome.truth = ResultTruth::Unknown;
                }
            }
            let complete = outcome.complete;
            let changed = pending.previous.as_ref().is_none_or(|p| {
                p.truth != outcome.truth
                    || p.value != outcome.value
                    || p.complete != outcome.complete
                    || p.quality != outcome.quality
            });
            if (changed && (pending.previous.is_some() || outcome.truth != ResultTruth::False))
                || final_result
            {
                // Result by exception: seal only what a reader of "last value" could
                // not know already, or what an incident, action or chained rule needs.
                let revision = pending
                    .previous
                    .as_ref()
                    .map(|p| p.revision.checked_add(1).ok_or(Error::Order))
                    .transpose()?
                    .unwrap_or(1);
                let incident = self.incident_due(
                    plan,
                    slot,
                    outcome.truth,
                    outcome.complete,
                    final_result,
                    pending.end,
                    key,
                );
                let needed = incident || self.consumers.contains(plan.id.as_str());
                let closes_now =
                    !is_tick && now >= pending.end.saturating_add(plan.late) && upstream_final;
                // Only a final last result with no other window open is a stable
                // basis: an open window can still be revised by late data.
                let unchanged = slot.windows.is_empty()
                    && slot
                        .last
                        .as_ref()
                        .is_some_and(|l| l.final_result && l.same(&outcome));
                if needed || !(unchanged || closes_now) {
                    let result = self.record(
                        plan,
                        instance,
                        row,
                        &pending,
                        key,
                        final_result,
                        revision,
                        outcome,
                        model,
                        &mut cost,
                    )?;
                    slot.last = Some(Last::of(&result));
                    // Incident records follow their result; a closing window keeps no
                    // previous revision, so its result moves into the output uncopied.
                    let mut follows = Vec::new();
                    self.incident(plan, slot, &result, now, &mut follows)?;
                    if final_result {
                        out.push(RulesRecord::RuleResult(result));
                    } else {
                        out.push(RulesRecord::RuleResult(result.clone()));
                        pending.previous = Some(result);
                    }
                    out.append(&mut follows);
                }
            }
            let detail = if !complete && plan.across {
                let view = InstanceView {
                    world: self.world,
                    plan,
                    model,
                    instance: instance.into(),
                    pack: self.pack,
                    chained: self.chained,
                    window: Some(&pending.window),
                    chained_refs: self.chained_refs,
                    row,
                };
                Some(format!(
                    "inputs unavailable on {}; open incident retained",
                    view.unavailable_members(pending.end, &mut cost)?.join(", ")
                ))
            } else {
                None
            };
            self.availability(plan, slot, instance, complete, now, detail, out)?;
            if final_result {
                slot.closed_until = Some(slot.closed_until.unwrap_or(i64::MIN).max(pending.end));
            } else {
                slot.windows.insert(key, pending);
            }
        }
        if is_tick && !had_pending {
            let view = InstanceView {
                world: self.world,
                plan,
                model,
                instance: instance.into(),
                pack: self.pack,
                chained: self.chained,
                window: None,
                chained_refs: self.chained_refs,
                row,
            };
            let (complete, detail) = if plan.across {
                let members = view.unavailable_members(at, &mut cost)?;
                (
                    members.is_empty(),
                    Some(format!(
                        "inputs unavailable on {}; open incident retained",
                        members.join(", ")
                    )),
                )
            } else {
                (
                    plan.inputs
                        .keys()
                        .all(|name| view.value(name, at).complete()),
                    None,
                )
            };
            self.availability(plan, slot, instance, complete, now, detail, out)?;
            settled = Some(complete);
        } else if is_tick && had_pending && slot.windows.is_empty() && !plan.across {
            // Every window closed in this visit. The next visit would only check
            // availability over the inputs; with every input known and no open health
            // state that check changes nothing, so the slot may sleep until an input can
            // change. Otherwise it stays awake (no claim is made).
            let view = InstanceView {
                world: self.world,
                plan,
                model,
                instance: instance.into(),
                pack: self.pack,
                chained: self.chained,
                window: None,
                chained_refs: self.chained_refs,
                row,
            };
            if !slot.health
                && slot.unavailable.is_none()
                && plan
                    .inputs
                    .keys()
                    .all(|name| view.value(name, at).complete())
            {
                settled = Some(true);
            }
        }
        Ok(Some((fired, settled)))
    }
    /// The next time any input of this slot can change without new evidence: a held value
    /// expiring, a gap edge, a future-dated reading, or metadata becoming effective.
    fn wake_at(
        &self,
        plan: &Plan,
        instance: &str,
        row: Row<'_>,
        now: i64,
        model: &dyn Model,
    ) -> i64 {
        let view = InstanceView {
            world: self.world,
            plan,
            model,
            instance: instance.into(),
            pack: self.pack,
            chained: self.chained,
            window: None,
            chained_refs: self.chained_refs,
            row,
        };
        view.next_change(now)
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "availability transition shares rule, instance and seal transaction"
    )]
    fn availability(
        &self,
        plan: &Plan,
        slot: &mut Slot,
        instance: &str,
        complete: bool,
        now: i64,
        detail: Option<String>,
        out: &mut Vec<RulesRecord>,
    ) -> Result<(), Error> {
        if complete {
            if slot.health {
                self.health(
                    plan,
                    instance,
                    HealthState::Ok,
                    now,
                    "inputs available",
                    out,
                )?;
            }
            slot.unavailable = None;
            slot.health = false;
        } else {
            let since = *slot.unavailable.get_or_insert(now);
            if !slot.health && now.saturating_sub(since) >= self.policy.unavailable_after {
                self.health(
                    plan,
                    instance,
                    HealthState::InputsUnavailable,
                    since,
                    detail
                        .as_deref()
                        .unwrap_or("inputs unavailable; open incident retained"),
                    out,
                )?;
                slot.health = true;
            }
        }
        Ok(())
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "result evaluation shares the instance work budget"
    )]
    fn result(
        &self,
        plan: &Plan,
        instance: &str,
        pending: &Pending,
        key: Hash32,
        final_result: bool,
        model: &dyn Model,
        cost: &mut usize,
    ) -> Result<RuleResult, Error> {
        let row = self.world.row(plan, instance, pending.end);
        let outcome = self.outcome(plan, instance, row, pending, model, cost)?;
        let revision = pending
            .previous
            .as_ref()
            .map(|p| p.revision.checked_add(1).ok_or(Error::Order))
            .transpose()?
            .unwrap_or(1);
        self.record(
            plan,
            instance,
            row,
            pending,
            key,
            final_result,
            revision,
            outcome,
            model,
            cost,
        )
    }
    /// Truth, value, completeness and quality of a window: all a reader of "last value" needs.
    fn outcome(
        &self,
        plan: &Plan,
        instance: &str,
        row: Row<'_>,
        pending: &Pending,
        model: &dyn Model,
        cost: &mut usize,
    ) -> Result<Outcome, Error> {
        let time = pending.end;
        let pack = self.world.pack(time).map(|p| &p.value).unwrap_or(self.pack);
        let view = InstanceView {
            world: self.world,
            plan,
            model,
            instance: instance.into(),
            pack,
            chained: self.chained,
            window: Some(&pending.window),
            chained_refs: self.chained_refs,
            row,
        };
        let condition = plan
            .condition
            .as_ref()
            .map(|e| eval(e, plan, &view, pack, time, cost))
            .transpose()?
            .unwrap_or_else(|| Evaluated::good(Value::Bool(true)));
        let value = plan
            .value
            .as_ref()
            .map(|e| eval(e, plan, &view, pack, time, cost))
            .transpose()?
            .unwrap_or_else(|| condition.clone());
        let complete = condition.complete() && value.complete();
        let truth = if plan.result_kind == "value" {
            ResultTruth::NotFlag
        } else {
            match condition.truth() {
                Truth::True => ResultTruth::True,
                Truth::False => ResultTruth::False,
                Truth::Unknown => ResultTruth::Unknown,
            }
        };
        let quality =
            if condition.quality == Quality::Uncertain || value.quality == Quality::Uncertain {
                Quality::Uncertain
            } else {
                Quality::Good
            };
        Ok(Outcome {
            truth,
            value: value.value,
            complete,
            quality,
        })
    }
    /// The sealed form of an outcome: lineage, decisions and the settings in force.
    #[expect(
        clippy::too_many_arguments,
        reason = "the record shares the instance work budget and its window identity"
    )]
    fn record(
        &self,
        plan: &Plan,
        instance: &str,
        row: Row<'_>,
        pending: &Pending,
        key: Hash32,
        final_result: bool,
        revision: u32,
        outcome: Outcome,
        model: &dyn Model,
        cost: &mut usize,
    ) -> Result<RuleResult, Error> {
        let time = pending.end;
        let pack = self.world.pack(time).map(|p| &p.value).unwrap_or(self.pack);
        let view = InstanceView {
            world: self.world,
            plan,
            model,
            instance: instance.into(),
            pack,
            chained: self.chained,
            window: Some(&pending.window),
            chained_refs: self.chained_refs,
            row,
        };
        let Outcome {
            truth,
            value,
            complete,
            quality,
        } = outcome;
        let mut decided = Vec::new();
        for (name, e) in &plan.lets {
            let v = eval(e, plan, &view, pack, time, cost)?;
            if matches!(v.value, Value::Bool(_) | Value::Unknown) {
                decided.push(Decision {
                    name: name.clone(),
                    truth: v.truth(),
                });
            }
        }
        decided.sort_by(|a, b| a.name.cmp(&b.name));
        let start = match pending.window {
            WindowKey::Span(start, _) => start,
            _ => time,
        };
        Ok(RuleResult {
            site: self.site.clone(),
            rule_id: plan.id.clone(),
            rule_def: plan.definition,
            binding_def: plan.binding,
            instance: instance_key(plan, instance),
            window: pending.window.clone(),
            event_time: time,
            result_key: key,
            revision,
            final_result,
            truth,
            value,
            complete,
            quality,
            as_of: view.as_of(start, time),
            inputs: view.lineage(start, time),
            decided,
            supersedes: pending.previous.as_ref().and_then(|p| {
                self.chained_refs
                    .get(&(p.result_key, p.revision))
                    .map(|(_, hash)| *hash)
            }),
        })
    }
    fn health(
        &self,
        plan: &Plan,
        instance: &str,
        state: HealthState,
        since: i64,
        detail: &str,
        out: &mut Vec<RulesRecord>,
    ) -> Result<(), Error> {
        self.emit(
            RulesRecord::RuleHealth(RuleHealth {
                site: self.site.clone(),
                rule_id: plan.id.clone(),
                instance: instance_key(plan, instance),
                state,
                since,
                detail: detail.into(),
            }),
            out,
        )
    }
    /// Whether `incident` would seal a transition for this result (same conditions, no effects).
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the incident transition over the parts of a result it reads"
    )]
    fn incident_due(
        &self,
        plan: &Plan,
        slot: &Slot,
        truth: ResultTruth,
        complete: bool,
        final_result: bool,
        event_time: i64,
        key: Hash32,
    ) -> bool {
        if slot.incident_unknown || plan.result_kind == "value" || !complete {
            return false;
        }
        if (plan.result_kind == "event" && !final_result)
            || slot
                .incident_start
                .is_some_and(|start| slot.incident.is_some() && event_time < start)
        {
            return false;
        }
        let early = plan.actions.iter().any(|a| a.early);
        if !final_result && !early {
            return false;
        }
        match truth {
            ResultTruth::True => {
                slot.incident.is_none()
                    || (final_result
                        && early
                        && slot.incident_provisional
                        && slot.incident.as_ref().is_some_and(|e| e.result_key == key))
            }
            ResultTruth::False => final_result && slot.incident.is_some(),
            _ => false,
        }
    }
    fn incident(
        &self,
        plan: &Plan,
        slot: &mut Slot,
        result: &RuleResult,
        now: i64,
        out: &mut Vec<RulesRecord>,
    ) -> Result<(), Error> {
        if slot.incident_unknown || plan.result_kind == "value" || !result.complete {
            return Ok(());
        }
        if (plan.result_kind == "event" && !result.final_result)
            || slot
                .incident_start
                .is_some_and(|start| slot.incident.is_some() && result.event_time < start)
        {
            return Ok(());
        }
        let early = plan.actions.iter().any(|a| a.early);
        if !result.final_result && !early {
            return Ok(());
        }
        if result.truth == ResultTruth::True {
            if slot.incident.is_none() {
                let episode = Episode {
                    binding: BindingId {
                        site: self.site.clone(),
                        rule: plan.id.clone(),
                    },
                    instance: result.instance.clone(),
                    window: result.window.clone(),
                };
                let event = IncidentEvent {
                    incident_key: episode.incident_key(),
                    site: self.site.clone(),
                    rule_id: plan.id.clone(),
                    instance: result.instance.clone(),
                    event: IncidentKind::Enter,
                    result_key: result.result_key,
                    result_revision: result.revision,
                };
                self.emit(RulesRecord::IncidentEvent(event.clone()), out)?;
                slot.incident = Some(event.clone());
                slot.incident_start = Some(result.event_time);
                slot.incident_provisional = !result.final_result;
                self.actions(plan, slot, result, &event, true, now, out)?;
                if plan.result_kind == "event" && result.final_result {
                    let exit = IncidentEvent {
                        event: IncidentKind::Exit,
                        ..event
                    };
                    self.emit(RulesRecord::IncidentEvent(exit.clone()), out)?;
                    self.actions(plan, slot, result, &exit, false, now, out)?;
                    slot.incident = None;
                }
            } else if result.final_result
                && early
                && slot.incident_provisional
                && slot
                    .incident
                    .as_ref()
                    .is_some_and(|e| e.result_key == result.result_key)
            {
                if let Some(event) = slot.incident.clone() {
                    let confirmed = IncidentEvent {
                        event: IncidentKind::Confirmed,
                        result_key: result.result_key,
                        result_revision: result.revision,
                        ..event
                    };
                    self.emit(RulesRecord::IncidentEvent(confirmed.clone()), out)?;
                    self.actions(plan, slot, result, &confirmed, true, now, out)?;
                }
                slot.early_actions.clear();
                slot.incident_provisional = false;
            }
        } else if result.truth == ResultTruth::False
            && result.final_result
            && let Some(event) = slot.incident.take()
        {
            let retract =
                early && slot.incident_provisional && event.result_key == result.result_key;
            let exit = IncidentEvent {
                event: if retract {
                    IncidentKind::Retracted
                } else {
                    IncidentKind::Exit
                },
                result_key: result.result_key,
                result_revision: result.revision,
                ..event
            };
            self.emit(RulesRecord::IncidentEvent(exit.clone()), out)?;
            if retract {
                for id in slot.early_actions.drain(..) {
                    self.emit(
                        RulesRecord::ActionRetraction(ActionRetraction {
                            action_id: id,
                            reason: "later data reversed the provisional result".into(),
                            result_key: result.result_key,
                        }),
                        out,
                    )?;
                }
            } else {
                self.actions(plan, slot, result, &exit, false, now, out)?;
            }
        }
        Ok(())
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "intent transition consumes the immutable result, incident and tick context"
    )]
    fn actions(
        &self,
        plan: &Plan,
        slot: &mut Slot,
        result: &RuleResult,
        event: &IncidentEvent,
        enter: bool,
        now: i64,
        out: &mut Vec<RulesRecord>,
    ) -> Result<(), Error> {
        let actions = plan
            .actions
            .iter()
            .filter(|a| {
                a.enter == enter
                    && (result.final_result || a.early)
                    && (event.event != IncidentKind::Confirmed || !a.early)
            })
            .collect::<Vec<_>>();
        if slot.cooldown_unknown
            || slot
                .budget_unknown_until
                .is_some_and(|until| result.event_time < until)
        {
            return Ok(());
        }
        let cooling_down = slot.cooldown.is_some_and(|until| result.event_time < until)
            && !(event.event == IncidentKind::Confirmed && !slot.early_actions.is_empty());
        for action in actions {
            let id = action_id(&event.incident_key, &action.name, 0);
            if cooling_down {
                self.health(
                    plan,
                    match &result.instance {
                        InstanceKey::Thing(id) => id,
                        InstanceKey::Across => "",
                    },
                    HealthState::ActionCooldown,
                    now,
                    "action suppressed by instance cooldown",
                    out,
                )?;
                continue;
            }
            let valid_until = result
                .event_time
                .checked_add(action.valid_for)
                .ok_or(Error::Order)?;
            let valid_until_wall = result
                .inputs
                .iter()
                .flat_map(|input| {
                    self.world
                        .reading_times
                        .get(&input.log)
                        .into_iter()
                        .flat_map(move |times| {
                            times
                                .range(input.first_seq..=input.last_seq)
                                .map(|(_, time)| time)
                        })
                })
                .filter(|(at, _, _)| *at <= result.event_time)
                .max_by_key(|(at, order, _)| (*at, *order))
                .map(|(at, _, wall)| {
                    valid_until
                        .checked_add(wall.checked_sub(*at).ok_or(Error::Order)?)
                        .ok_or(Error::Order)
                })
                .transpose()?
                .unwrap_or(valid_until);
            if now > valid_until_wall {
                self.health(
                    plan,
                    match &result.instance {
                        InstanceKey::Thing(id) => id,
                        InstanceKey::Across => "",
                    },
                    HealthState::ActionExpired,
                    now,
                    "action skipped: too old",
                    out,
                )?;
                continue;
            }
            let bucket = result.event_time.div_euclid(self.policy.action_interval);
            let (period, used) = slot.action_budget.get_or_insert((bucket, 0));
            if *period != bucket {
                *period = bucket;
                *used = 0;
            }
            if *used >= self.policy.actions_per_interval {
                self.health(
                    plan,
                    match &result.instance {
                        InstanceKey::Thing(id) => id,
                        InstanceKey::Across => "",
                    },
                    HealthState::ActionBudget,
                    now,
                    "action suppressed by instance budget",
                    out,
                )?;
                continue;
            }
            *used += 1;
            let target = action.parameters["target"].as_str().unwrap_or("");
            let of_action = action.parameters["of_action"]
                .as_str()
                .map(|name| action_id(&event.incident_key, name, 0));
            self.emit(
                RulesRecord::ActionRequest(ActionRequest {
                    action_id: id,
                    site: self.site.clone(),
                    incident_key: event.incident_key,
                    action: action.name.clone(),
                    step: 0,
                    of_action,
                    principal: format!("rule {} v{}", plan.id.as_str(), plan.version),
                    policy: self.intent_policy,
                    target_scope: self.site.as_str().into(),
                    target_instance: target.into(),
                    target_entity_kind: action.parameters["entity_kind"]
                        .as_str()
                        .unwrap_or("")
                        .into(),
                    target_external_id: action.parameters["external_id"]
                        .as_str()
                        .map(str::to_owned),
                    expected_revision: None,
                    operation: action.operation.clone(),
                    parameters: Bytes(serde_json::to_vec(&action.parameters)?),
                    valid_until_event: valid_until,
                    valid_until_wall,
                }),
                out,
            )?;
            if !result.final_result {
                slot.early_actions.push(id);
            }
            slot.cooldown = Some(
                slot.cooldown
                    .unwrap_or(i64::MIN)
                    .max(result.event_time.saturating_add(action.cooldown)),
            );
        }
        Ok(())
    }
}
fn instance_key(plan: &Plan, instance: &str) -> InstanceKey {
    if plan.across {
        InstanceKey::Across
    } else {
        InstanceKey::Thing(instance.into())
    }
}
fn consumers(plans: &[std::sync::Arc<Plan>]) -> BTreeSet<String> {
    plans
        .iter()
        .flat_map(|p| p.inputs.values())
        .filter_map(|input| input.of["result"].as_str().map(str::to_owned))
        .collect()
}
fn eval(
    expression: &Expression,
    plan: &Plan,
    view: &dyn View,
    pack: &Pack,
    at: i64,
    cost: &mut usize,
) -> Result<Evaluated, Error> {
    Ok(evaluate::evaluate(
        &expand(expression, &plan.lets, cost, plan.expression_depth)?,
        view,
        pack,
        at,
        cost,
    )?)
}
fn triggers(
    plan: &Plan,
    view: &dyn View,
    pack: &Pack,
    slot: &mut Slot,
    at: i64,
    tick: bool,
    cost: &mut usize,
) -> Result<bool, Error> {
    let mut fire = false;
    for (index, trigger) in plan.triggers.iter().enumerate() {
        match trigger {
            Trigger::Every(ms) => {
                if tick {
                    let bucket = at.div_euclid(*ms);
                    let previous = slot.last_every.insert(index, bucket);
                    if previous.is_some_and(|old| old != bucket)
                        || (previous.is_none() && at.rem_euclid(*ms) == 0)
                    {
                        fire = true;
                    }
                }
            }
            Trigger::Change(names, bands) => {
                for name in names {
                    let value = view.value(name, at).value;
                    if value == Value::Unknown {
                        continue;
                    }
                    if slot.last_values.get(name) == Some(&Value::Unknown) {
                        slot.last_values.insert(name.clone(), value);
                        continue;
                    }
                    let previous = slot.last_values.get(name);
                    let changed = if let (Some(previous), Some(band)) = (previous, bands.get(name))
                    {
                        fn numeric(v: &Value) -> Option<f64> {
                            match v {
                                Value::Integer(v, _) => Some(*v as f64),
                                Value::Quantity(v, _) => Some(v.get()),
                                _ => None,
                            }
                        }
                        if let (Value::Integer(a, au), Value::Integer(b, bu), Value::Integer(d, du)) =
                            (previous, &value, band)
                            && au == bu
                            && au == du
                            && *d >= 0
                        {
                            a.abs_diff(*b) > d.unsigned_abs()
                        } else {
                            match (numeric(previous), numeric(&value), numeric(band)) {
                                (Some(a), Some(b), Some(d)) => (a - b).abs() > d,
                                _ => previous != &value,
                            }
                        }
                    } else {
                        previous != Some(&value)
                    };
                    if changed {
                        fire = true;
                        slot.last_values.insert(name.clone(), value);
                    }
                }
            }
            Trigger::Rise(e) | Trigger::Fall(e) => {
                let truth = eval(e, plan, view, pack, at, cost)?.truth();
                let previous = slot.edges.get(&index).copied();
                if truth != Truth::Unknown {
                    slot.edges.insert(index, truth);
                }
                fire |= if matches!(trigger, Trigger::Rise(_)) {
                    previous == Some(Truth::False) && truth == Truth::True
                } else {
                    previous == Some(Truth::True) && truth == Truth::False
                };
            }
            Trigger::Hysteresis(on, off) => {
                let previous = slot.edges.get(&index).copied().unwrap_or(Truth::Unknown);
                let on = eval(on, plan, view, pack, at, cost)?.truth();
                let off = eval(off, plan, view, pack, at, cost)?.truth();
                let next = match (on, off) {
                    (Truth::True, Truth::False) => Truth::True,
                    (Truth::False, Truth::True) => Truth::False,
                    (Truth::False, Truth::False) => previous,
                    _ => Truth::Unknown,
                };
                slot.edges.insert(index, next);
                fire |= next != Truth::Unknown && next != previous;
            }
        }
    }
    Ok(fire)
}

#[cfg(test)]
mod transaction_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use kyubi_core::{
        Chain, ChannelAddress, DeviceId, EdgeId, LogKind, MonoNs, PayloadEncoding, RawReading,
        RunId, SourceChannel, TimestampMs,
    };

    fn policy() -> Policy {
        Policy {
            document_bytes: 65536,
            expression_depth: 64,
            expression_cost: 100000,
            samples_per_rule: 1_000_000,
            instances_per_rule: 4,
            windows_per_instance: 32,
            rule_state_budget: 800_000_000,
            checkpoint_bytes: 8_000_000,
            checkpoint_interval: 10000,
            tick_interval: 1000,
            max_source_skew: 10000,
            unavailable_after: 2000,
            input_rate: 10,
            input_rates: BTreeMap::new(),
            sample_bytes: 256,
            report_records: 100000,
            input_records_per_tick: 100000,
            output_records_per_tick: 100000,
            rules: 100,
            actions_per_interval: 100,
            action_interval: 60000,
            evaluation_workers: 1,
        }
    }
    fn engine() -> Engine {
        let pack = Pack::parse(
            include_bytes!("../../../rules-packs/default/pack.json"),
            65536,
        )
        .unwrap();
        let rule = "schema: kyubi.rule/v1\nid: test-rule\nversion: 1\nabout: Fixture\nowner: role:test\nscope: {for_each: {kind: machine}}\ninputs:\n  x: {of: this, measure: quantity, unit: '1', quality: good, hold_up_to: 20s}\nwindows:\n  sample: {span: 2s, ends_at: tick 2s}\nwhen: [{on_change: [x]}, {every: 2s}]\nlate_up_to: 2s\nresult: {name: high, kind: flag, condition: 'x > 10', value: 'last(x)'}\nactions:\n  - {name: note, on: enter, do: {notify: {target: console}}, valid_for: 10s}\ntests: fixture.test.yaml\n";
        let binding = "schema: kyubi.binding/v1\nrule: test-rule\nsite: site-a\nversion: 1\nbinding: {label: test}\n";
        let plan = Plan::check(rule, binding, &pack, &policy(), BTreeMap::new()).unwrap();
        Engine::new(
            SiteId::new("site-a").unwrap(),
            LogId {
                edge: EdgeId::new("edge-a").unwrap(),
                kind: LogKind::Rules,
            },
            vec![plan],
            pack,
            policy(),
            Hash32::from_bytes([0; 32]),
        )
        .unwrap()
    }
    fn raw_log() -> LogId {
        LogId {
            edge: EdgeId::new("edge-a").unwrap(),
            kind: LogKind::Raw,
        }
    }
    fn reading(at: i64) -> Record {
        Record::RawPayload(RawReading {
            channel: SourceChannel {
                device: DeviceId::new("device-a").unwrap(),
                adapter: "simulator".into(),
                address: ChannelAddress::new("value").unwrap(),
                encoding: PayloadEncoding::I64Be,
            },
            payload: 1i64.to_be_bytes().to_vec().into(),
            run: RunId::new(1),
            t_wall: TimestampMs::new(at),
            t_origin: Some(TimestampMs::new(at)),
            t_mono: MonoNs::new(0),
            source_id: None,
            source_quality: None,
            late: None,
        })
    }
    /// An engine holding `n` readings of evidence: histories, reading times, retained.
    fn holding(n: usize) -> (Engine, Chain) {
        let mut engine = engine();
        let log = raw_log();
        let mut chain = Chain::new(log.clone());
        for i in 0..n {
            let envelope = chain.append(reading(i as i64)).unwrap();
            engine
                .world
                .histories
                .entry("channel")
                .push(
                    &log,
                    &envelope,
                    Value::Integer(1, "1".into()),
                    0,
                    i as u64,
                    usize::MAX,
                )
                .unwrap();
            engine
                .world
                .reading_times
                .entry(log.clone())
                .or_default()
                .insert(envelope.id().get(), (i as i64, i as u64, i as i64));
            engine.retain_evidence(log.clone(), envelope, i as i64);
        }
        (engine, chain)
    }
    fn evidence(e: &Engine) -> String {
        format!(
            "{:?} {:?} {:?} {:?} {}",
            e.world.histories.get("channel").map(|h| h.readings().len()),
            e.world.reading_times,
            e.retained
                .iter()
                .map(|(l, e, at)| (l.clone(), e.id(), *at))
                .collect::<Vec<_>>(),
            e.retained_sizes,
            e.retained_bytes
        )
    }

    #[test]
    fn a_rolled_back_tick_leaves_the_evidence_exactly_as_it_was() {
        let (mut engine, mut chain) = holding(50);
        let before = evidence(&engine);
        let undo = engine.begin();
        // The tick adds evidence, prunes the old, drops evidence: all undone.
        for at in 50..60 {
            let envelope = chain.append(reading(at)).unwrap();
            engine
                .world
                .histories
                .entry("channel")
                .push(
                    &raw_log(),
                    &envelope,
                    Value::Integer(1, "1".into()),
                    0,
                    at as u64,
                    usize::MAX,
                )
                .unwrap();
            engine.retain_evidence(raw_log(), envelope, at);
        }
        engine.world.prune(40);
        engine.drop_evidence(|_, e| e.id().get() % 3 != 0);
        assert_ne!(evidence(&engine), before);
        engine.rollback(undo);
        assert_eq!(evidence(&engine), before);
    }

    #[test]
    fn opening_and_sealing_a_tick_costs_the_same_however_large_the_retained_window() {
        // Per tick, the undo is a journal of what changed, never a copy of the window: the
        // cost of opening and sealing a tick does not grow with the evidence held.
        let time = |n: usize| {
            let (mut engine, _) = holding(n);
            let started = std::time::Instant::now();
            for _ in 0..200 {
                let undo = engine.begin();
                engine.commit(undo);
            }
            started.elapsed()
        };
        let small = time(1_000).max(std::time::Duration::from_micros(200));
        let large = time(100_000);
        // A copy would cost about 100 times more; allow scheduling noise, not growth.
        assert!(large < small * 8, "window x100: {small:?} -> {large:?}");
    }
    #[test]
    fn reporting_receipts_refresh_rules_with_exact_observation_evidence() {
        let log = raw_log();
        let mut chain = Chain::new(log.clone());
        let mut world = World::default();
        let first = chain.append(reading(1000)).unwrap();
        world.apply(&log, &first, 1000, &policy()).unwrap();
        let Record::RawPayload(last) = reading(2000) else {
            panic!("fixture")
        };
        let channel = last.channel.id().to_string();
        let receipt = kyubi_observation_contract::testing::receipt(last, 25);
        let row = chain.append(Record::of(&receipt).unwrap()).unwrap();
        world.apply(&log, &row, 2000, &policy()).unwrap();
        let history = world.histories.get(&channel).unwrap();
        assert_eq!(
            history.readings().len(),
            2,
            "one actual last observation, no invented intermediate samples"
        );
        assert_eq!(history.readings().last().unwrap().wall, 2000);
        assert_eq!(world.reading_times[&log][&row.id().get()].2, 2000);
    }
}
