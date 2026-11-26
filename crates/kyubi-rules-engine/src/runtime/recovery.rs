//! Bounded evidence reconstruction when opaque checkpoint state cannot be decoded.
use super::{Engine, Error, Pending, Slot};
use crate::{model::Model, plan::Trigger, world::World};
use kyubi_core::{Envelope, Hash32, LogId};
use kyubi_rules_contract::rules::{
    HealthState, IncidentKind, InstanceKey, Position, RulesRecord, Tick, Truth,
};
use std::collections::BTreeMap;

pub(crate) struct Rebuild {
    pub tail_start: usize,
    pub floor: i64,
    pub tick: Tick,
    pub evidence: Vec<(LogId, Envelope, i64)>,
    pub input_heads: BTreeMap<LogId, Hash32>,
    pub sealed: Vec<Envelope>,
}
fn held(expression: &kyubi_rules_lang::expression::Expression) -> bool {
    use kyubi_rules_lang::expression::Expression;
    match expression {
        Expression::Call(name, args) => name == "held" || args.iter().any(|(_, e)| held(e)),
        Expression::Unary(_, e) => held(e),
        Expression::Binary(_, a, b) => held(a) || held(b),
        Expression::Atom(_) => false,
    }
}
impl Engine {
    pub(crate) fn recovery_cursor(&self, positions: &[Position]) -> Self {
        let mut cursor = self.clone();
        cursor.positions = positions.iter().map(|p| (p.log.clone(), p.seq)).collect();
        cursor
    }
    pub(crate) fn rebuild(
        &mut self,
        input: Rebuild,
        model: &dyn Model,
    ) -> Result<Vec<Envelope>, Error> {
        let mut next = self.clone();
        next.forget();
        next.world = World::default();
        next.next_wake = None;
        next.slots.clear();
        next.chained.clear();
        next.chained_refs.clear();
        next.retained.clear();
        next.retained_sizes.clear();
        next.retained_bytes = 0;
        next.world.history_start = Some(input.floor);
        next.pending_definitions.clear();
        let mut evidence = input.evidence;
        evidence.sort_by(|a, b| (a.2, &a.0, a.1.id()).cmp(&(b.2, &b.0, b.1.id())));
        evidence.dedup_by(|a, b| a.0 == b.0 && a.1.id() == b.1.id());
        for (log, envelope, at) in evidence {
            next.world.apply(&log, &envelope, at, &next.policy)?;
            next.definition(envelope.record(), at, model, &mut Vec::new())?;
            next.retain_evidence(log, envelope, at);
        }
        for envelope in input.sealed[..input.tail_start]
            .iter()
            .rev()
            .take_while(|e| !matches!(crate::rules_of(e.record()), Some(RulesRecord::Tick(_))))
        {
            if let Some(RulesRecord::RuleCheckpoint(c)) = crate::rules_of(envelope.record())
                && !super::checkpoint::is_without_rules(&c)
                && !next.plans.iter().any(|p| {
                    p.id == c.rule_id && p.definition == c.rule_def && p.binding == c.binding_def
                })
            {
                return Err(Error::Evidence(format!(
                    "checkpoint definition evidence missing for {}",
                    c.rule_id.as_str()
                )));
            }
        }
        next.index(model)?;
        next.positions = input
            .tick
            .positions
            .iter()
            .map(|p| (p.log.clone(), p.seq))
            .collect();
        next.input_heads = input.input_heads;
        next.now = Some(input.tick.event_time);
        next.head = input.sealed[..input.tail_start]
            .last()
            .map(kyubi_core::ChainHead::of);
        let complete_history = input.sealed.first().is_some_and(|e| e.id().get() == 1)
            && input
                .sealed
                .windows(2)
                .all(|pair| pair[0].id().get().checked_add(1) == Some(pair[1].id().get()));
        let mut notices = Vec::new();
        for plan in &next.plans {
            let instances = next
                .world
                .snapshot(input.tick.event_time)
                .map(|s| model.instances(&s.value, &plan.kind))
                .unwrap_or_default();
            let instances = if plan.across {
                vec![String::new()]
            } else {
                instances
            };
            for instance in instances {
                let mut slot = Slot {
                    incident_unknown: !complete_history,
                    ..Slot::default()
                };
                for (index, trigger) in plan.triggers.iter().enumerate() {
                    match trigger {
                        Trigger::Hysteresis(_, _) => {
                            slot.edges.insert(index, Truth::Unknown);
                        }
                        Trigger::Every(ms) => {
                            slot.last_every
                                .insert(index, input.tick.event_time.div_euclid(*ms));
                        }
                        Trigger::Rise(_) | Trigger::Fall(_) => {
                            slot.edges.insert(index, Truth::Unknown);
                        }
                        Trigger::Change(names, _) => {
                            for name in names {
                                slot.last_values.insert(
                                    name.clone(),
                                    kyubi_rules_contract::rules::Value::Unknown,
                                );
                            }
                        }
                    }
                }
                if plan
                    .triggers
                    .iter()
                    .any(|t| matches!(t, Trigger::Hysteresis(_, _)))
                {
                    notices.push((plan.clone(),instance.clone(),"state rebuilt: hysteresis latch unknown after an unreadable checkpoint format"));
                }
                if plan
                    .condition
                    .iter()
                    .chain(plan.value.iter())
                    .chain(plan.lets.iter().map(|(_, e)| e))
                    .chain(plan.selector.iter())
                    .chain(plan.triggers.iter().flat_map(|t| match t {
                        Trigger::Rise(e) | Trigger::Fall(e) => vec![e],
                        Trigger::Hysteresis(on, off) => vec![on, off],
                        _ => Vec::new(),
                    }))
                    .any(held)
                {
                    notices.push((
                        plan.clone(),
                        instance.clone(),
                        "state rebuilt: held-since unknown after an unreadable checkpoint format",
                    ));
                }
                if plan.triggers.iter().any(|t| {
                    matches!(
                        t,
                        Trigger::Change(_, _) | Trigger::Rise(_) | Trigger::Fall(_)
                    )
                }) {
                    notices.push((plan.clone(),instance.clone(),"state rebuilt: previous trigger value unknown after an unreadable checkpoint format"));
                }
                if !plan.actions.is_empty() {
                    slot.budget_unknown_until = Some(
                        input
                            .tick
                            .event_time
                            .div_euclid(next.policy.action_interval)
                            .saturating_add(1)
                            .saturating_mul(next.policy.action_interval),
                    );
                    notices.push((plan.clone(),instance.clone(),"state rebuilt: action budget unknown after an unreadable checkpoint format"));
                }
                slot.cooldown_unknown = plan.actions.iter().any(|a| a.cooldown > 0);
                if slot.cooldown_unknown {
                    notices.push((
                        plan.clone(),
                        instance.clone(),
                        "state rebuilt: cooldown unknown after an unreadable checkpoint format",
                    ));
                }
                next.slots.insert(plan.id.as_str(), &instance, slot);
            }
        }
        // Frozen result/incident records are readable independently of the opaque state.
        // Restore their last transitions; never interpret the unknown checkpoint bytes.
        let mut last_result = None;
        let opened: Vec<_> = input
            .sealed
            .iter()
            .map(|envelope| crate::rules_of(envelope.record()))
            .collect();
        for (envelope, opened) in input.sealed.iter().zip(&opened) {
            match opened {
                Some(RulesRecord::RuleResult(r)) => {
                    last_result = Some(r);
                    let instance = match &r.instance {
                        InstanceKey::Thing(id) => id.clone(),
                        InstanceKey::Across => String::new(),
                    };
                    if let Some(slot) = next.slots.get_mut(r.rule_id.as_str(), &instance) {
                        slot.last = Some(super::Last::of(r));
                        if r.final_result {
                            slot.windows.remove(&r.result_key);
                            slot.closed_until =
                                Some(slot.closed_until.unwrap_or(i64::MIN).max(r.event_time));
                        } else if r.event_time >= input.floor {
                            slot.windows.insert(
                                r.result_key,
                                Pending {
                                    window: r.window.clone(),
                                    end: r.event_time,
                                    previous: Some(r.clone()),
                                },
                            );
                        }
                    }
                    if r.event_time >= input.floor {
                        next.chained.insert(
                            (
                                r.rule_id.as_str().into(),
                                instance,
                                format!("{:?}", r.window),
                            ),
                            r.clone(),
                        );
                        next.chained_refs.insert(
                            (r.result_key, r.revision),
                            (
                                kyubi_core::RecordRef {
                                    log: next.log.clone(),
                                    seq: envelope.id(),
                                },
                                *envelope.hash(),
                            ),
                        );
                    }
                }
                Some(RulesRecord::IncidentEvent(event)) => {
                    let instance = match &event.instance {
                        InstanceKey::Thing(id) => id.clone(),
                        InstanceKey::Across => String::new(),
                    };
                    if let Some(slot) = next.slots.get_mut(event.rule_id.as_str(), &instance) {
                        match event.event {
                            IncidentKind::Enter | IncidentKind::Confirmed => {
                                slot.incident = Some(event.clone());
                                let opening = last_result.filter(|r| {
                                    r.result_key == event.result_key
                                        && r.revision == event.result_revision
                                });
                                slot.incident_start = opening.map(|r| r.event_time);
                                slot.incident_unknown =
                                    opening.is_none() && event.event != IncidentKind::Confirmed;
                                slot.incident_provisional = event.event == IncidentKind::Enter
                                    && opening.is_some_and(|r| !r.final_result);
                                if event.event == IncidentKind::Confirmed {
                                    slot.early_actions.clear();
                                }
                            }
                            IncidentKind::Exit | IncidentKind::Retracted => {
                                slot.incident_unknown = false;
                                slot.incident = None;
                                slot.incident_start = None;
                            }
                        }
                    }
                }
                Some(RulesRecord::ActionRequest(action)) => {
                    let found = next
                        .slots
                        .iter()
                        .find(|(_, _, s)| {
                            s.incident
                                .as_ref()
                                .is_some_and(|i| i.incident_key == action.incident_key)
                                && s.incident_provisional
                        })
                        .map(|(rule, instance, _)| (rule.to_owned(), instance.to_owned()));
                    if let Some((rule, instance)) = found {
                        next.slots
                            .entry(&rule, &instance)
                            .early_actions
                            .push(action.action_id);
                    }
                }
                Some(RulesRecord::ActionRetraction(action)) => {
                    next.slots.for_each_mut(|slot| {
                        slot.early_actions.retain(|id| id != &action.action_id);
                    });
                }
                _ => {}
            }
        }
        for (rule, instance, slot) in next.slots.iter() {
            if slot.incident_unknown
                && let Some(plan) = next.plans.iter().find(|p| p.id.as_str() == rule)
            {
                notices.push((
                    plan.clone(),
                    instance.to_owned(),
                    "state rebuilt: incident state unknown after an unreadable checkpoint format",
                ));
            }
        }
        let mut output = Vec::new();
        for (plan, instance, detail) in notices {
            next.health(
                &plan,
                &instance,
                HealthState::InputsUnavailable,
                input.tick.event_time,
                detail,
                &mut output,
            )?;
        }
        next.checkpoint(&mut output)?;
        *self = next;
        Ok(output)
    }
}
