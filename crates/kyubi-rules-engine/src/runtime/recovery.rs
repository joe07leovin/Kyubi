//! Bounded evidence reconstruction when opaque checkpoint state cannot be decoded.
use super::{Engine, Error, Pending, Slot, instance_key};
use crate::{model::Model, plan::Trigger, world::World};
use kyubi_core::{
    Envelope, Hash32, LogId, Record,
    rules::{HealthState, IncidentKind, InstanceKey, Position, RulesRecord, Tick, Truth},
};
use std::collections::BTreeMap;

pub(crate) struct Rebuild {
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
        next.world = World::default();
        next.slots.clear();
        next.chained.clear();
        next.chained_refs.clear();
        next.retained.clear();
        next.world.history_start = Some(input.floor);
        let mut evidence = input.evidence;
        evidence.sort_by(|a, b| (a.2, &a.0, a.1.id()).cmp(&(b.2, &b.0, b.1.id())));
        evidence.dedup_by(|a, b| a.0 == b.0 && a.1.id() == b.1.id());
        for (log, envelope, at) in evidence {
            next.world.apply(&log, &envelope, at, &next.policy)?;
            next.retained.push((log, envelope, at));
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
        next.head = input.sealed.last().cloned();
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
                let mut slot = Slot::default();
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
                                slot.last_values
                                    .insert(name.clone(), kyubi_core::rules::Value::Unknown);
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
                next.slots.insert((plan.id.as_str().into(), instance), slot);
            }
        }
        // Frozen result/incident records are readable independently of the opaque state.
        // Restore their last transitions; never interpret the unknown checkpoint bytes.
        for envelope in &input.sealed {
            match envelope.record() {
                Record::Rules(RulesRecord::RuleResult(r)) => {
                    let instance = match &r.instance {
                        InstanceKey::Thing(id) => id.clone(),
                        InstanceKey::Across => String::new(),
                    };
                    if let Some(slot) = next
                        .slots
                        .get_mut(&(r.rule_id.as_str().into(), instance.clone()))
                    {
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
                Record::Rules(RulesRecord::IncidentEvent(event)) => {
                    let instance = match &event.instance {
                        InstanceKey::Thing(id) => id.clone(),
                        InstanceKey::Across => String::new(),
                    };
                    if let Some(slot) = next
                        .slots
                        .get_mut(&(event.rule_id.as_str().into(), instance))
                    {
                        match event.event {
                            IncidentKind::Enter | IncidentKind::Confirmed => {
                                slot.incident = Some(event.clone());
                                slot.incident_start = next
                                    .chained
                                    .values()
                                    .find(|r| r.result_key == event.result_key)
                                    .map(|r| r.event_time);
                                slot.incident_provisional = false;
                            }
                            IncidentKind::Exit | IncidentKind::Retracted => {
                                slot.incident = None;
                                slot.incident_start = None;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let mut output = Vec::new();
        for (plan, instance, detail) in notices {
            let already=input.sealed.iter().rev().take_while(|e|!matches!(e.record(),Record::Rules(RulesRecord::Tick(_)))).any(|e|matches!(e.record(),Record::Rules(RulesRecord::RuleHealth(h)) if h.rule_id==plan.id&&h.instance==instance_key(&plan,&instance)&&h.detail==detail));
            if !already {
                next.health(
                    &plan,
                    &instance,
                    HealthState::InputsUnavailable,
                    input.tick.event_time,
                    detail,
                    &mut output,
                )?;
            }
        }
        next.checkpoint(&mut output)?;
        *self = next;
        Ok(output)
    }
}
