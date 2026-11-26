//! Checkpoints encode retained evidence and transition state, never unbounded output history.
use super::{Engine, Error, Last, Pending, Slot};
use kyubi_core::{Envelope, Hash32, Record, SeqId};
use kyubi_rules_contract::rules::{
    Bytes, Finite, InstanceKey, Quality, ResultTruth, RuleCheckpoint, RulesRecord, Truth, Value,
    WindowKey,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// Internal checkpoint state version; an unknown version requests bounded historical recovery.
pub const STATE_FORMAT: u32 = 3;
/// The name a checkpoint taken with no rule carries; it is told apart by its definitions.
const NO_RULES: &str = "no-rules";
/// The definition hashes of a checkpoint taken with no rule.
const NO_DEFINITION: Hash32 = Hash32::from_bytes([0; 32]);
/// A checkpoint taken with no rule, not one of a rule.
pub fn is_without_rules(checkpoint: &RuleCheckpoint) -> bool {
    checkpoint.rule_def == NO_DEFINITION && checkpoint.binding_def == NO_DEFINITION
}
#[derive(Debug, Serialize, Deserialize)]
enum Cell {
    Unknown,
    Bool(bool),
    Integer(i64, String),
    Quantity(f64, String),
    Text(String),
    Thing(String),
}
impl From<&Value> for Cell {
    fn from(v: &Value) -> Self {
        match v {
            Value::Unknown => Self::Unknown,
            Value::Bool(v) => Self::Bool(*v),
            Value::Integer(v, u) => Self::Integer(*v, u.clone()),
            Value::Quantity(v, u) => Self::Quantity(v.get(), u.clone()),
            Value::Text(v) => Self::Text(v.clone()),
            Value::Thing(v) => Self::Thing(v.clone()),
        }
    }
}
impl Cell {
    fn value(self) -> Result<Value, Error> {
        Ok(match self {
            Self::Unknown => Value::Unknown,
            Self::Bool(v) => Value::Bool(v),
            Self::Integer(v, u) => Value::Integer(v, u),
            Self::Quantity(v, u) => Value::Quantity(Finite::new(v)?, u),
            Self::Text(v) => Value::Text(v),
            Self::Thing(v) => Value::Thing(v),
        })
    }
}
#[derive(Debug, Serialize, Deserialize)]
enum Window {
    Span(i64, i64),
    Trigger(String, u64),
}
impl Window {
    fn capture(w: &WindowKey) -> Result<Self, Error> {
        match w {
            WindowKey::Span(a, b) => Ok(Self::Span(*a, *b)),
            WindowKey::Trigger(r) => Ok(Self::Trigger(r.log.to_string(), r.seq.get())),
            _ => Err(Error::Evidence("unsupported checkpoint window".into())),
        }
    }
    fn restore(self) -> Result<WindowKey, Error> {
        Ok(match self {
            Self::Span(a, b) => WindowKey::Span(a, b),
            Self::Trigger(log, seq) => WindowKey::Trigger(kyubi_core::RecordRef {
                log: log.parse()?,
                seq: SeqId::new(seq)?,
            }),
        })
    }
}
#[derive(Debug, Serialize, Deserialize)]
struct WindowState {
    key: String,
    window: Window,
    end: i64,
    previous: Option<Vec<u8>>,
}
/// A slot's last sealed result: with every slot of every rule in a checkpoint, the full
/// state a reader starts from before applying the results sealed after it.
#[derive(Debug, Serialize, Deserialize)]
struct LastState {
    truth: u8,
    value: Cell,
    complete: bool,
    quality: u8,
    event_time: i64,
    final_result: bool,
}
impl LastState {
    fn capture(l: &Last) -> Self {
        Self {
            truth: l.truth as u8,
            value: Cell::from(&l.value),
            complete: l.complete,
            quality: l.quality as u8,
            event_time: l.event_time,
            final_result: l.final_result,
        }
    }
    fn restore(self) -> Result<Last, Error> {
        Ok(Last {
            truth: match self.truth {
                1 => ResultTruth::False,
                2 => ResultTruth::True,
                3 => ResultTruth::Unknown,
                4 => ResultTruth::NotFlag,
                _ => return Err(Error::Evidence("checkpoint result truth".into())),
            },
            value: self.value.value()?,
            complete: self.complete,
            quality: match self.quality {
                1 => Quality::Good,
                2 => Quality::Uncertain,
                _ => return Err(Error::Evidence("checkpoint result quality".into())),
            },
            event_time: self.event_time,
            final_result: self.final_result,
        })
    }
}
#[derive(Debug, Serialize, Deserialize)]
struct SlotState {
    rule: String,
    instance: String,
    last: Option<LastState>,
    windows: Vec<WindowState>,
    last_values: BTreeMap<String, Cell>,
    edges: BTreeMap<usize, u8>,
    last_every: BTreeMap<usize, i64>,
    incident: Option<Vec<u8>>,
    incident_start: Option<i64>,
    incident_provisional: bool,
    incident_unknown: bool,
    early_actions: Vec<String>,
    cooldown: Option<i64>,
    cooldown_unknown: bool,
    action_budget: Option<(i64, usize)>,
    budget_unknown_until: Option<i64>,
    unavailable: Option<i64>,
    health: bool,
    closed_until: Option<i64>,
}
#[derive(Debug, Serialize, Deserialize)]
struct State {
    site: String,
    log: String,
    #[serde(default)]
    degraded: BTreeMap<String, String>,
    /// Rules paused by a person; absent in checkpoints of earlier versions (none paused).
    #[serde(default)]
    paused: Vec<String>,
    now: Option<i64>,
    merged: u64,
    history_start: Option<i64>,
    positions: Vec<(String, u64)>,
    input_heads: Vec<(String, String)>,
    retained: Vec<(String, u64, String, i64)>,
    group: Vec<String>,
    external_names: Vec<BTreeMap<String, kyubi_expr::evaluate::Type>>,
    slots: Vec<SlotState>,
    chained: Vec<(String, String, String, Vec<u8>)>,
    definitions: Vec<(Vec<u8>, Vec<u8>)>,
    pending_definitions: super::PendingDefinitions,
    chained_refs: Vec<(String, u32, String, u64, String)>,
}
/// The last sealed result of every slot of a checkpoint's rule, for readers that rebuild
/// each rule's result at every second as "last value" from a checkpoint and later results.
/// # Errors
/// Refuses an unknown state format, a digest mismatch or a corrupt state.
pub fn last_results(checkpoint: &RuleCheckpoint) -> Result<Vec<(InstanceKey, Last)>, Error> {
    if checkpoint.state_format != STATE_FORMAT {
        return Err(Error::CheckpointFormat(checkpoint.state_format));
    }
    if Hash32::from_bytes(Sha256::digest(&checkpoint.state.0).into()) != checkpoint.state_digest {
        return Err(Error::Evidence("checkpoint digest mismatch".into()));
    }
    let state: State = serde_json::from_slice(&checkpoint.state.0)?;
    state
        .slots
        .into_iter()
        .filter(|s| s.rule == checkpoint.rule_id.as_str())
        .filter_map(|s| {
            // An `across` rule keeps its one slot under the empty instance name.
            let instance = if s.instance.is_empty() {
                InstanceKey::Across
            } else {
                InstanceKey::Thing(s.instance)
            };
            s.last.map(|l| l.restore().map(|l| (instance, l)))
        })
        .collect()
}
fn encoded(record: RulesRecord) -> Result<Vec<u8>, Error> {
    Ok(Envelope::seal(
        SeqId::FIRST,
        Hash32::from_bytes([0; 32]),
        record.into_record()?,
    )
    .to_bytes())
}
fn decoded(bytes: &[u8]) -> Result<RulesRecord, Error> {
    match Envelope::decode(bytes)?.open::<RulesRecord>() {
        Some(r) => Ok(r?),
        None => Err(Error::Evidence(
            "checkpoint contained a non-rules state record".into(),
        )),
    }
}
impl Engine {
    pub(super) fn checkpoint(&mut self, out: &mut Vec<Envelope>) -> Result<(), Error> {
        if self.plans.is_empty() {
            return self.checkpoint_without_rules(out);
        }
        for plan in self.plans.clone() {
            let channels = self
                .world
                .subscriptions
                .iter()
                .filter(|(_, members)| members.iter().any(|(rule, _)| rule == plan.id.as_str()))
                .map(|((_, channel), _)| channel.clone())
                .collect::<BTreeSet<_>>();
            let result_keys = self
                .chained
                .values()
                .filter(|r| r.rule_id == plan.id)
                .chain(
                    self.slots
                        .of(plan.id.as_str())
                        .flat_map(|(_, s)| s.windows.values())
                        .filter_map(|w| w.previous.as_ref()),
                )
                .map(|r| (r.result_key, r.revision))
                .collect::<BTreeSet<_>>();
            let mut slots = Vec::new();
            for (instance, slot) in self.slots.of(plan.id.as_str()) {
                let rule = plan.id.as_str();
                let mut windows = Vec::new();
                for (key, w) in &slot.windows {
                    windows.push(WindowState {
                        key: key.to_string(),
                        window: Window::capture(&w.window)?,
                        end: w.end,
                        previous: w
                            .previous
                            .clone()
                            .map(|r| encoded(RulesRecord::RuleResult(r)))
                            .transpose()?,
                    });
                }
                slots.push(SlotState {
                    rule: rule.to_owned(),
                    instance: instance.to_owned(),
                    last: slot.last.as_ref().map(LastState::capture),
                    windows,
                    last_values: slot
                        .last_values
                        .iter()
                        .map(|(n, v)| (n.clone(), Cell::from(v)))
                        .collect(),
                    edges: slot.edges.iter().map(|(k, v)| (*k, *v as u8)).collect(),
                    last_every: slot.last_every.iter().map(|(k, v)| (*k, *v)).collect(),
                    incident: slot
                        .incident
                        .clone()
                        .map(|r| encoded(RulesRecord::IncidentEvent(r)))
                        .transpose()?,
                    incident_start: slot.incident_start,
                    incident_provisional: slot.incident_provisional,
                    incident_unknown: slot.incident_unknown,
                    early_actions: slot.early_actions.iter().map(ToString::to_string).collect(),
                    cooldown: slot.cooldown,
                    cooldown_unknown: slot.cooldown_unknown,
                    action_budget: slot.action_budget,
                    budget_unknown_until: slot.budget_unknown_until,
                    unavailable: slot.unavailable,
                    health: slot.health,
                    closed_until: slot.closed_until,
                });
            }
            let state = State {
                site: self.site.as_str().into(),
                log: self.log.to_string(),
                degraded: self.degraded.clone(),
                paused: self.paused.iter().cloned().collect(),
                now: self.now,
                merged: self.world.merged,
                history_start: self.world.history_start,
                positions: self
                    .positions
                    .iter()
                    .map(|(l, s)| (l.to_string(), *s))
                    .collect(),
                input_heads: self
                    .input_heads
                    .iter()
                    .map(|(l, h)| (l.to_string(), h.to_string()))
                    .collect(),
                retained: self
                    .retained
                    .iter()
                    .filter(|(_, e, _)| {
                        let channel = match e.record() {
                            Record::RawPayload(r) => Some(r.channel.id().to_string()),
                            Record::DataGap(g) => Some(g.channel.to_string()),
                            _ => None,
                        };
                        channel.is_none_or(|channel| channels.contains(&channel))
                    })
                    .map(|(l, e, t)| (l.to_string(), e.id().get(), e.hash().to_string(), *t))
                    .collect(),
                external_names: vec![plan.names.clone()],
                group: self
                    .plans
                    .iter()
                    .map(|p| p.id.as_str().to_owned())
                    .collect(),
                slots,
                chained: self
                    .chained
                    .iter()
                    .filter(|((r, _, _), _)| r == plan.id.as_str())
                    .map(|((r, i, w), v)| {
                        Ok((
                            r.clone(),
                            i.clone(),
                            w.clone(),
                            encoded(RulesRecord::RuleResult(v.clone()))?,
                        ))
                    })
                    .collect::<Result<_, Error>>()?,
                chained_refs: self
                    .chained_refs
                    .iter()
                    .filter(|(key, _)| result_keys.contains(key))
                    .map(|((k, r), (reference, h))| {
                        (
                            k.to_string(),
                            *r,
                            reference.log.to_string(),
                            reference.seq.get(),
                            h.to_string(),
                        )
                    })
                    .collect(),
                pending_definitions: self
                    .pending_definitions
                    .iter()
                    .filter(|(id, _)| id.as_str() == plan.id.as_str())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
                definitions: vec![(plan.canonical.clone(), plan.binding_canonical.clone())],
            };
            let state = serde_json::to_vec(&state)?;
            if state.len() > self.policy.checkpoint_bytes {
                self.degrade(
                    &plan,
                    self.now.unwrap_or(0),
                    &format!(
                        "checkpoint_bytes exceeded: {} > {}",
                        state.len(),
                        self.policy.checkpoint_bytes
                    ),
                    out,
                )?;
                continue;
            }
            let state_digest = Hash32::from_bytes(Sha256::digest(&state).into());
            let positions = self.positions();
            let mut as_of = BTreeMap::new();
            for s in self.world.snapshots.iter() {
                as_of.insert(
                    format!("context.{}.{}", s.reference.log, s.reference.seq),
                    s.reference.clone(),
                );
            }
            for s in self.world.packs.iter() {
                as_of.insert(
                    format!("pack.{}.{}", s.reference.log, s.reference.seq),
                    s.reference.clone(),
                );
            }
            for (name, entries) in &self.world.settings {
                for s in entries {
                    as_of.insert(
                        format!("settings.{name}.{}.{}", s.reference.log, s.reference.seq),
                        s.reference.clone(),
                    );
                }
            }
            for (log, envelope, _) in &self.retained {
                if matches!(crate::rules_of(envelope.record()), Some(RulesRecord::RuleDefinition(d)) if d.rule_id==plan.id)
                    || matches!(crate::rules_of(envelope.record()), Some(RulesRecord::BindingDefinition(d)) if d.rule_id==plan.id)
                {
                    as_of.insert(
                        format!("definition.{log}.{}", envelope.id()),
                        kyubi_core::RecordRef {
                            log: log.clone(),
                            seq: envelope.id(),
                        },
                    );
                }
            }
            self.emit(
                RulesRecord::RuleCheckpoint(RuleCheckpoint {
                    rule_id: plan.id.clone(),
                    rule_def: plan.definition,
                    binding_def: plan.binding,
                    positions: positions.clone(),
                    as_of: as_of
                        .into_iter()
                        .map(|(name, reference)| kyubi_rules_contract::rules::AsOf {
                            name,
                            reference,
                        })
                        .collect(),
                    state_format: STATE_FORMAT,
                    state: Bytes(state.clone()),
                    state_digest,
                }),
                out,
            )?;
        }
        Ok(())
    }
    /// With no rule there is still a state to resume from: the positions, the time and the
    /// plant context the next rule reads. Without it a restart replays every tick since the
    /// first (audit N11). One record, marked by zero definition hashes (a rule's definition
    /// hash is a digest, never zero), with no slot and no channel evidence: what a rule's
    /// checkpoint keeps of the channels it does not read.
    fn checkpoint_without_rules(&mut self, out: &mut Vec<Envelope>) -> Result<(), Error> {
        let state = State {
            site: self.site.as_str().into(),
            log: self.log.to_string(),
            degraded: self.degraded.clone(),
            paused: self.paused.iter().cloned().collect(),
            now: self.now,
            merged: self.world.merged,
            history_start: self.world.history_start,
            positions: self
                .positions
                .iter()
                .map(|(l, s)| (l.to_string(), *s))
                .collect(),
            input_heads: self
                .input_heads
                .iter()
                .map(|(l, h)| (l.to_string(), h.to_string()))
                .collect(),
            retained: self
                .retained
                .iter()
                .filter(|(_, e, _)| {
                    !matches!(e.record(), Record::RawPayload(_) | Record::DataGap(_))
                })
                .map(|(l, e, t)| (l.to_string(), e.id().get(), e.hash().to_string(), *t))
                .collect(),
            external_names: Vec::new(),
            group: Vec::new(),
            slots: Vec::new(),
            chained: Vec::new(),
            chained_refs: Vec::new(),
            pending_definitions: self.pending_definitions.clone(),
            definitions: Vec::new(),
        };
        let state = serde_json::to_vec(&state)?;
        if state.len() > self.policy.checkpoint_bytes {
            // Nothing to degrade without a rule: the restart replays, as before.
            return Ok(());
        }
        let state_digest = Hash32::from_bytes(Sha256::digest(&state).into());
        let positions = self.positions();
        self.emit(
            RulesRecord::RuleCheckpoint(RuleCheckpoint {
                rule_id: kyubi_rules_contract::rules::RuleId::new(NO_RULES)?,
                rule_def: NO_DEFINITION,
                binding_def: NO_DEFINITION,
                positions,
                as_of: Vec::new(),
                state_format: STATE_FORMAT,
                state: Bytes(state),
                state_digest,
            }),
            out,
        )
    }

    /// References required to restore a checkpoint group, deduplicated across rules.
    /// # Errors
    /// Refuses unknown formats, corrupt payloads, and incomplete groups.
    pub fn checkpoint_evidence(
        &self,
        envelopes: &[Envelope],
    ) -> Result<Vec<kyubi_core::RecordRef>, Error> {
        let state = self.checkpoint_state(envelopes)?;
        state
            .retained
            .into_iter()
            .map(|(log, seq, _, _)| {
                Ok(kyubi_core::RecordRef {
                    log: log.parse()?,
                    seq: SeqId::new(seq)?,
                })
            })
            .collect()
    }

    fn checkpoint_state(&self, envelopes: &[Envelope]) -> Result<State, Error> {
        let mut combined: Option<State> = None;
        let mut ids = Vec::new();
        for envelope in envelopes {
            let Some(RulesRecord::RuleCheckpoint(checkpoint)) = crate::rules_of(envelope.record())
            else {
                return Err(Error::Evidence("expected checkpoint group".into()));
            };
            if checkpoint.state_format != STATE_FORMAT {
                return Err(Error::CheckpointFormat(checkpoint.state_format));
            }
            if checkpoint.state.0.len() > self.policy.checkpoint_bytes
                || Hash32::from_bytes(Sha256::digest(&checkpoint.state.0).into())
                    != checkpoint.state_digest
            {
                return Err(Error::Evidence("checkpoint size or digest mismatch".into()));
            }
            let state: State = serde_json::from_slice(&checkpoint.state.0)?;
            if state.site != self.site.as_str() || state.log != self.log.to_string() {
                return Err(Error::Evidence(
                    "checkpoint belongs to another site or log".into(),
                ));
            }
            if !is_without_rules(&checkpoint) {
                ids.push(checkpoint.rule_id.as_str().to_owned());
            }
            if let Some(all) = &mut combined {
                if all.now != state.now
                    || all.positions != state.positions
                    || all.group != state.group
                    || all.input_heads != state.input_heads
                    || all.merged != state.merged
                {
                    return Err(Error::Evidence("inconsistent checkpoint group".into()));
                }
                all.retained.extend(state.retained);
                all.slots.extend(state.slots);
                all.chained.extend(state.chained);
                all.chained_refs.extend(state.chained_refs);
                all.definitions.extend(state.definitions);
                all.external_names.extend(state.external_names);
                all.pending_definitions.extend(state.pending_definitions);
                all.paused.extend(state.paused);
            } else {
                combined = Some(state);
            }
        }
        let mut state = combined.ok_or_else(|| Error::Evidence("empty checkpoint group".into()))?;
        if state.group != ids {
            return Err(Error::Evidence("incomplete checkpoint group".into()));
        }
        state
            .retained
            .sort_by_cached_key(|a| (a.3, a.0.parse::<kyubi_core::LogId>().ok(), a.1));
        state.retained.dedup();
        Ok(state)
    }

    /// Restore a complete per-rule checkpoint group from verified sealed source evidence.
    /// State and the output head change together only after every record validates.
    /// # Errors
    /// Refuses corrupt/oversized state, incomplete groups, wrong site/log, or missing evidence.
    pub fn restore(
        &mut self,
        envelopes: &[Envelope],
        evidence: &BTreeMap<(kyubi_core::LogId, SeqId), Envelope>,
    ) -> Result<(), Error> {
        let state = self.checkpoint_state(envelopes)?;
        let envelope = envelopes
            .last()
            .ok_or_else(|| Error::Evidence("empty checkpoint group".into()))?;
        let mut next = self.clone();
        next.forget();
        next.degraded = state.degraded.clone();
        next.paused = state.paused.iter().cloned().collect();
        next.slots.clear();
        next.chained.clear();
        next.world = crate::world::World::default();
        next.retained.clear();
        next.retained_sizes.clear();
        next.retained_bytes = 0;
        for (log, seq, _, at) in &state.retained {
            let key = (log.parse()?, SeqId::new(*seq)?);
            if let Some(envelope) = evidence.get(&key)
                && matches!(
                    crate::rules_of(envelope.record()),
                    Some(RulesRecord::SettingsRevision(_))
                )
            {
                next.world.apply(&key.0, envelope, *at, &next.policy)?;
            }
        }
        next.world.merged = 0;
        for (log, seq, hash, at) in state.retained {
            let log: kyubi_core::LogId = log.parse()?;
            let seq = SeqId::new(seq)?;
            let envelope = evidence
                .get(&(log.clone(), seq))
                .ok_or_else(|| Error::Evidence("checkpoint source evidence is missing".into()))?
                .clone();
            if envelope.id() != seq || envelope.hash().to_string() != hash {
                return Err(Error::Evidence(
                    "checkpoint source evidence hash mismatch".into(),
                ));
            }
            next.policy = next.effective_policy(at)?;
            next.world.apply(&log, &envelope, at, &next.policy)?;
            next.retain_evidence(log, envelope, at);
        }
        next.policy = next.effective_policy(state.now.unwrap_or(0))?;
        next.world.merged = state.merged;
        next.world.history_start = state.history_start;
        let mut plans = Vec::new();
        for ((rule, binding), names) in state.definitions.into_iter().zip(state.external_names) {
            let text = std::str::from_utf8(&rule)
                .map_err(|_| Error::Evidence("checkpoint rule text".into()))?;
            let binding = std::str::from_utf8(&binding)
                .map_err(|_| Error::Evidence("checkpoint binding text".into()))?;
            plans.push(crate::plan::Plan::check(
                text,
                binding,
                next.world
                    .pack(state.now.unwrap_or(0))
                    .map(|p| &p.value)
                    .unwrap_or(&next.pack),
                &next.policy,
                names,
            )?);
        }
        next.refused_cycles = crate::plan::cyclic(&plans);
        let mut order = crate::plan::ready(&plans, &next.policy);
        next.blocked = plans
            .iter()
            .enumerate()
            .filter(|(i, _)| !order.contains(i))
            .map(|(_, p)| p.id.as_str().to_owned())
            .collect();
        order.extend((0..plans.len()).filter(|i| next.blocked.contains(plans[*i].id.as_str())));
        next.plans = order
            .into_iter()
            .map(|i| std::sync::Arc::new(plans[i].clone()))
            .collect();
        next.consumers = super::consumers(&next.plans);
        for s in state.slots {
            let mut windows = super::Small::default();
            for w in s.windows {
                let previous = w
                    .previous
                    .map(|bytes| match decoded(&bytes)? {
                        RulesRecord::RuleResult(r) => Ok(r),
                        _ => Err(Error::Evidence("checkpoint window record".into())),
                    })
                    .transpose()?;
                windows.insert(
                    w.key.parse()?,
                    Pending {
                        window: w.window.restore()?,
                        end: w.end,
                        previous,
                    },
                );
            }
            let incident = s
                .incident
                .map(|bytes| match decoded(&bytes)? {
                    RulesRecord::IncidentEvent(r) => Ok(r),
                    _ => Err(Error::Evidence("checkpoint incident record".into())),
                })
                .transpose()?;
            let edges = s
                .edges
                .into_iter()
                .map(|(k, v)| {
                    Ok((
                        k,
                        match v {
                            1 => Truth::False,
                            2 => Truth::True,
                            3 => Truth::Unknown,
                            _ => return Err(Error::Evidence("checkpoint truth".into())),
                        },
                    ))
                })
                .collect::<Result<_, Error>>()?;
            next.slots.insert(
                &s.rule,
                &s.instance,
                Slot {
                    journaled: 0,
                    last: s.last.map(LastState::restore).transpose()?,
                    windows,
                    last_values: s
                        .last_values
                        .into_iter()
                        .map(|(k, v)| Ok((k, v.value()?)))
                        .collect::<Result<_, Error>>()?,
                    edges,
                    last_every: s.last_every.into_iter().collect(),
                    incident,
                    incident_start: s.incident_start,
                    incident_provisional: s.incident_provisional,
                    incident_unknown: s.incident_unknown,
                    early_actions: s
                        .early_actions
                        .into_iter()
                        .map(|v| v.parse().map_err(Error::from))
                        .collect::<Result<_, _>>()?,
                    cooldown: s.cooldown,
                    cooldown_unknown: s.cooldown_unknown,
                    action_budget: s.action_budget,
                    budget_unknown_until: s.budget_unknown_until,
                    unavailable: s.unavailable,
                    health: s.health,
                    closed_until: s.closed_until,
                },
            );
        }
        for (rule, instance, window, bytes) in state.chained {
            let RulesRecord::RuleResult(result) = decoded(&bytes)? else {
                return Err(Error::Evidence("checkpoint chained result".into()));
            };
            next.chained.insert((rule, instance, window), result);
        }
        next.chained_refs = state
            .chained_refs
            .into_iter()
            .map(|(k, r, l, s, h)| {
                Ok((
                    (k.parse()?, r),
                    (
                        kyubi_core::RecordRef {
                            log: l.parse()?,
                            seq: SeqId::new(s)?,
                        },
                        h.parse()?,
                    ),
                ))
            })
            .collect::<Result<_, Error>>()?;
        next.positions = state
            .positions
            .into_iter()
            .map(|(l, s)| Ok((l.parse()?, s)))
            .collect::<Result<_, Error>>()?;
        next.input_heads = state
            .input_heads
            .into_iter()
            .map(|(l, h)| Ok((l.parse()?, h.parse()?)))
            .collect::<Result<_, Error>>()?;
        next.pending_definitions = state.pending_definitions;
        next.now = state.now;
        next.head = Some(kyubi_core::ChainHead::of(envelope));
        next.schedule_idle();
        *self = next;
        Ok(())
    }
}
