//! Deterministic transitions over sealed ticks and source positions; no ambient I/O.
use std::collections::{BTreeMap, BTreeSet};
pub mod checkpoint;
pub(crate) mod recovery;
use crate::{
    evaluate::{self, Evaluated, View},
    model::Model,
    plan::{self, Plan, Policy, Trigger},
    world::{InstanceView, World, expand},
};
use kyubi_core::rules::{
    ActionRequest, ActionRetraction, BindingId, Bytes, Decision, Episode, HealthState,
    IncidentEvent, IncidentKind, InstanceKey, Position, Quality, ResultTruth, RuleHealth,
    RuleResult, RuleSkip, RulesRecord, SiteId, SkipReason, Tick, Truth, Value, WindowKey,
    action_id,
};
use kyubi_core::{Envelope, Hash32, LogId, LogKind, Record, RecordRef, SeqId};
use kyubi_rules_lang::{expression::Expression, pack::Pack};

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
    History(#[from] crate::history::Error),
    /// Frozen encoding/identifier failure.
    #[error(transparent)]
    Value(#[from] kyubi_core::ValueError),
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
#[derive(Debug, Clone, Default)]
struct Slot {
    windows: BTreeMap<Hash32, Pending>,
    last_values: BTreeMap<String, Value>,
    edges: BTreeMap<usize, Truth>,
    last_every: BTreeMap<usize, i64>,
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
    slots: BTreeMap<(String, String), Slot>,
    consumers: BTreeSet<String>,
    blocked: BTreeSet<String>,
    refused_cycles: BTreeSet<String>,
    degraded: BTreeMap<String, String>,
    chained: BTreeMap<(String, String, String), RuleResult>,
    chained_refs: BTreeMap<(Hash32, u32), (RecordRef, Hash32)>,
    positions: BTreeMap<LogId, u64>,
    input_heads: BTreeMap<LogId, Hash32>,
    pending_definitions: PendingDefinitions,
    now: Option<i64>,
    next_wake: Option<i64>,
    head: Option<Envelope>,
    pub(crate) retained: Vec<(LogId, std::sync::Arc<Envelope>, i64)>,
    retained_sizes: BTreeMap<(LogId, SeqId), usize>,
    retained_bytes: usize,
    intent_policy: Hash32,
}
impl Engine {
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
            refused_cycles: BTreeSet::new(),
            degraded: BTreeMap::new(),
            plans,
            pack,
            world: World::default(),
            slots: BTreeMap::new(),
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
            intent_policy,
        })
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
        ] {
            match self.world.setting(name, at) {
                Value::Unknown => {}
                Value::Integer(n, unit) if unit.is_empty() || unit == "1" => {
                    *target = usize::try_from(n)
                        .map_err(|_| Error::Evidence(format!("setting {name} must be positive")))?;
                }
                _ => {
                    return Err(Error::Evidence(format!(
                        "setting {name} requires an integer byte count"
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
    pub fn head(&self) -> Option<&Envelope> {
        self.head.as_ref()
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
            let mut output = Vec::new();
            self.emit(RulesRecord::Tick(tick.clone()), &mut output)?;
            self.now = Some(tick.event_time);
            return Ok(output);
        }
        let mut next = self.clone();
        let output = next.apply_tick(tick, rows, model)?;
        *self = next;
        Ok(output)
    }
    // The host already owns a disposable proposed state; avoid a second transaction clone.
    pub(crate) fn tick_owned(
        &mut self,
        tick: Tick,
        rows: BTreeMap<LogId, Vec<Envelope>>,
        model: &dyn Model,
    ) -> Result<Vec<Envelope>, Error> {
        self.apply_tick(tick, rows, model)
    }
    fn retain_evidence(&mut self, log: LogId, envelope: Envelope, at: i64) {
        let bytes = Envelope::stored_len(envelope.record());
        self.retained_bytes = self.retained_bytes.saturating_add(bytes);
        self.retained_sizes
            .insert((log.clone(), envelope.id()), bytes);
        self.retained.push((log, std::sync::Arc::new(envelope), at));
    }
    fn emit(&mut self, record: RulesRecord, out: &mut Vec<Envelope>) -> Result<(), Error> {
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
        if let Record::Rules(RulesRecord::RuleResult(r)) = envelope.record() {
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
        self.head = Some(envelope.clone());
        out.push(envelope);
        Ok(())
    }
    fn index(&mut self, model: &dyn Model) -> Result<(), Error> {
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
                for instance in &members {
                    for (name, input) in &plan.inputs {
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
                        std::sync::Arc::make_mut(&mut self.world.points).insert(
                            (
                                snapshot.value.version.clone(),
                                plan.definition,
                                instance.clone(),
                                name.clone(),
                            ),
                            point,
                        );
                    }
                }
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
                if let Record::Rules(r) = envelope.record() {
                    r.validate()?;
                    if r.log_kind() != log.kind {
                        return Err(Error::Order);
                    }
                }
                hash = *envelope.hash();
                seq = envelope.id().get();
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
            if let Record::Rules(RulesRecord::SettingsRevision(revision)) = envelope.record() {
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
        self.index(model)?;
        let mut out = Vec::new();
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
                e.record(),
                Record::Rules(RulesRecord::RuleDefinition(_) | RulesRecord::BindingDefinition(_))
            )
        });
        for (log, envelope) in merged {
            if matches!(envelope.record(),Record::Rules(RulesRecord::SettingsRevision(s)) if s.site != self.site)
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
                let id = match envelope.record() {
                    Record::Rules(RulesRecord::RuleDefinition(d)) => d.rule_id.clone(),
                    Record::Rules(RulesRecord::BindingDefinition(d)) => d.rule_id.clone(),
                    _ => return Err(cause),
                };
                // The rejected proposal is consumed, but never replaces the active definition.
                // Removing its pending pair also allows a later corrected proposal to retry.
                self.pending_definitions.remove(id.as_str());
                let instances = self
                    .slots
                    .keys()
                    .filter(|(rule, _)| rule == id.as_str())
                    .map(|(_, instance)| {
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
            self.index(model)?;
            self.retain_evidence(log.clone(), envelope.clone(), tick.event_time);
            if matches!(
                envelope.record(),
                Record::RawPayload(_) | Record::DataGap(_) | Record::ContextSnapshot(_)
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
        let mut keep = BTreeSet::new();
        for history in self.world.histories.values() {
            for r in history.readings() {
                keep.insert((r.reference.log.clone(), r.reference.seq));
            }
            for g in history.gaps() {
                keep.insert((g.reference.log.clone(), g.reference.seq));
            }
        }
        for s in self.world.snapshots.iter() {
            keep.insert((s.reference.log.clone(), s.reference.seq));
        }
        for p in self.world.packs.iter() {
            keep.insert((p.reference.log.clone(), p.reference.seq));
        }
        for s in self.world.settings.values().flatten() {
            keep.insert((s.reference.log.clone(), s.reference.seq));
        }
        let mut definitions = BTreeSet::new();
        for (log, envelope, _) in self.retained.iter().rev() {
            let identity = match envelope.record() {
                Record::Rules(RulesRecord::RuleDefinition(d))
                    if self
                        .plans
                        .iter()
                        .any(|p| p.id == d.rule_id && p.definition == d.def_hash) =>
                {
                    Some((d.rule_id.as_str(), false))
                }
                Record::Rules(RulesRecord::BindingDefinition(d))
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
                keep.insert((log.clone(), envelope.id()));
            }
        }
        self.retained.retain(|(l, e, _)| {
            let key = (l.clone(), e.id());
            if keep.contains(&key) {
                true
            } else {
                self.retained_bytes = self
                    .retained_bytes
                    .saturating_sub(self.retained_sizes.remove(&key).unwrap_or(0));
                false
            }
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
        if tick.event_time.rem_euclid(self.policy.checkpoint_interval) == 0 {
            self.checkpoint(&mut out)?;
        }
        self.schedule_idle();
        Ok(out)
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
        let mut wake = next_boundary(self.policy.checkpoint_interval);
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
        for ((rule, _), slot) in &self.slots {
            if let Some(plan) = self.plans.iter().find(|p| p.id.as_str() == rule) {
                for pending in slot.windows.values() {
                    let close = pending.end.saturating_add(plan.late);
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
    fn evaluate_all(
        &mut self,
        at: i64,
        now: i64,
        trigger: &RecordRef,
        is_tick: bool,
        model: &dyn Model,
        out: &mut Vec<Envelope>,
    ) -> Result<(), Error> {
        for plan in self.plans.clone() {
            if self.blocked.contains(plan.id.as_str()) {
                continue;
            }
            let Some(snapshot) = self.world.snapshot(at) else {
                continue;
            };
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
            let mut instances = if let Some(channel) = affected {
                self.world
                    .subscriptions
                    .get(&(snapshot.value.version.clone(), channel))
                    .map(|members| {
                        members
                            .iter()
                            .filter(|(rule, _)| rule == plan.id.as_str())
                            .map(|(_, instance)| instance.clone())
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                self.world
                    .members
                    .get(&(snapshot.value.version.clone(), plan.kind.clone()))
                    .cloned()
                    .unwrap_or_else(|| model.instances(&snapshot.value, &plan.kind))
            };
            if instances.len() > self.policy.instances_per_rule {
                return Err(Error::Evidence(format!(
                    "{} instance budget exceeded",
                    plan.id.as_str()
                )));
            }
            if plan.across && !instances.is_empty() {
                instances = vec![String::new()];
            }
            for instance in instances {
                let mut cost = self.policy.expression_cost;
                let slot_key = (plan.id.as_str().into(), instance.clone());
                let mut slot = self.slots.remove(&slot_key).unwrap_or_default();
                let pack = self.world.pack(at).map(|p| &p.value).unwrap_or(&self.pack);
                let view = InstanceView {
                    world: &self.world,
                    plan: &plan,
                    model,
                    instance: instance.clone(),
                    pack,
                    chained: &self.chained,
                    window: None,
                    chained_refs: &self.chained_refs,
                };
                if let Some(selector) = &plan.selector
                    && !plan.across
                    && eval(selector, &plan, &view, pack, at, &mut cost)?.truth() != Truth::True
                {
                    self.slots.insert(slot_key, slot);
                    continue;
                }
                let fired = !self.degraded.contains_key(plan.id.as_str())
                    && triggers(&plan, &view, pack, &mut slot, at, is_tick, &mut cost)?;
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
                                    instance: instance_key(&plan, &instance),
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
                            instance: instance_key(&plan, &instance),
                            window: window.clone(),
                        };
                        slot.windows
                            .entry(episode.result_key(&plan.definition, &plan.binding))
                            .or_insert(Pending {
                                window,
                                end,
                                previous: None,
                            });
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
                        world: &self.world,
                        plan: &plan,
                        model,
                        instance: instance.clone(),
                        pack: &self.pack,
                        chained: &self.chained,
                        window: Some(&pending.window),
                        chained_refs: &self.chained_refs,
                    }
                    .upstream_final(pending.end, &mut cost)?;
                    let final_result =
                        is_tick && now >= pending.end.saturating_add(plan.late) && upstream_final;
                    let mut result = self.result(
                        &plan,
                        &instance,
                        &pending,
                        key,
                        final_result,
                        model,
                        &mut cost,
                    )?;
                    if self.degraded.contains_key(plan.id.as_str())
                        || plan.triggers.iter().enumerate().any(|(i, t)| {
                            matches!(t, Trigger::Hysteresis(_, _))
                                && slot.edges.get(&i) == Some(&Truth::Unknown)
                        })
                    {
                        result.complete = false;
                        result.value = Value::Unknown;
                        if result.truth != ResultTruth::NotFlag {
                            result.truth = ResultTruth::Unknown;
                        }
                    }
                    let complete = result.complete;
                    let changed = pending.previous.as_ref().is_none_or(|p| {
                        p.truth != result.truth
                            || p.value != result.value
                            || p.complete != result.complete
                            || p.quality != result.quality
                    });
                    if (changed
                        && (pending.previous.is_some() || result.truth != ResultTruth::False))
                        || final_result
                    {
                        self.emit(RulesRecord::RuleResult(result.clone()), out)?;
                        self.incident(&plan, &mut slot, &result, now, out)?;
                        pending.previous = Some(result);
                    }
                    let detail = if !complete && plan.across {
                        let view = InstanceView {
                            world: &self.world,
                            plan: &plan,
                            model,
                            instance: instance.clone(),
                            pack: &self.pack,
                            chained: &self.chained,
                            window: Some(&pending.window),
                            chained_refs: &self.chained_refs,
                        };
                        Some(format!(
                            "inputs unavailable on {}; open incident retained",
                            view.unavailable_members(pending.end, &mut cost)?.join(", ")
                        ))
                    } else {
                        None
                    };
                    self.availability(&plan, &mut slot, &instance, complete, now, detail, out)?;
                    if final_result {
                        slot.closed_until =
                            Some(slot.closed_until.unwrap_or(i64::MIN).max(pending.end));
                    } else {
                        slot.windows.insert(key, pending);
                    }
                }
                if is_tick && !had_pending {
                    let view = InstanceView {
                        world: &self.world,
                        plan: &plan,
                        model,
                        instance: instance.clone(),
                        pack: &self.pack,
                        chained: &self.chained,
                        window: None,
                        chained_refs: &self.chained_refs,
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
                    self.availability(&plan, &mut slot, &instance, complete, now, detail, out)?;
                }
                self.slots.insert(slot_key, slot);
            }
        }
        Ok(())
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "availability transition shares rule, instance and seal transaction"
    )]
    fn availability(
        &mut self,
        plan: &Plan,
        slot: &mut Slot,
        instance: &str,
        complete: bool,
        now: i64,
        detail: Option<String>,
        out: &mut Vec<Envelope>,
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
        let time = pending.end;
        let pack = self
            .world
            .pack(time)
            .map(|p| &p.value)
            .unwrap_or(&self.pack);
        let view = InstanceView {
            world: &self.world,
            plan,
            model,
            instance: instance.into(),
            pack,
            chained: &self.chained,
            window: Some(&pending.window),
            chained_refs: &self.chained_refs,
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
        let revision = pending
            .previous
            .as_ref()
            .map(|p| p.revision.checked_add(1).ok_or(Error::Order))
            .transpose()?
            .unwrap_or(1);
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
            value: value.value,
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
    fn definition(
        &mut self,
        record: &Record,
        now: i64,
        model: &dyn Model,
        out: &mut Vec<Envelope>,
    ) -> Result<(), Error> {
        let (id, rule, binding) = match record {
            Record::Rules(RulesRecord::RuleDefinition(r)) => {
                (r.rule_id.as_str(), Some(r.canonical.0.as_slice()), None)
            }
            Record::Rules(RulesRecord::BindingDefinition(b)) if b.site == self.site => {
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
                    .or_insert_with(|| crate::evaluate::Type::Number(unit.clone()));
            }
        }
        let new = Plan::check(rule, binding, pack, &self.policy, names)?;
        if new.id.as_str() != id {
            return Err(Error::Evidence(
                "definition identity differs from its canonical body".into(),
            ));
        }
        if let Record::Rules(RulesRecord::RuleDefinition(definition)) = record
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
            && self
                .slots
                .iter()
                .any(|((rule, _), slot)| rule == id && slot.incident.is_some())
        {
            return Err(Error::Evidence(
                "action renames refused while an incident is open".into(),
            ));
        }
        for key in self
            .slots
            .keys()
            .filter(|(rule, _)| rule == id)
            .cloned()
            .collect::<Vec<_>>()
        {
            let Some(mut slot) = self.slots.remove(&key) else {
                continue;
            };
            let mut cost = self.policy.expression_cost;
            let previous_windows = std::mem::take(&mut slot.windows);
            for (result_key, pending) in &previous_windows {
                let mut result =
                    self.result(&old, &key.1, pending, *result_key, true, model, &mut cost)?;
                if pending.end > now {
                    result.complete = false;
                    result.value = Value::Unknown;
                    if result.truth != ResultTruth::NotFlag {
                        result.truth = ResultTruth::Unknown;
                    }
                }
                self.emit(RulesRecord::RuleResult(result.clone()), out)?;
                self.incident(&old, &mut slot, &result, now, out)?;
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
            self.slots.insert(key, slot);
        }
        std::sync::Arc::make_mut(&mut self.world.indexed).clear();
        std::sync::Arc::make_mut(&mut self.world.points).clear();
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
        self.degraded.insert(plan.id.as_str().into(), cause.into());
        let instances = self
            .slots
            .keys()
            .filter(|(rule, _)| rule == plan.id.as_str())
            .map(|(_, instance)| instance.clone())
            .collect::<Vec<_>>();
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
    fn health(
        &mut self,
        plan: &Plan,
        instance: &str,
        state: HealthState,
        since: i64,
        detail: &str,
        out: &mut Vec<Envelope>,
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
    fn incident(
        &mut self,
        plan: &Plan,
        slot: &mut Slot,
        result: &RuleResult,
        now: i64,
        out: &mut Vec<Envelope>,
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
        &mut self,
        plan: &Plan,
        slot: &mut Slot,
        result: &RuleResult,
        event: &IncidentEvent,
        enter: bool,
        now: i64,
        out: &mut Vec<Envelope>,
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
