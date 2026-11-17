//! Effective-dated, bounded evidence projections consumed by every evaluation mode.
use crate::{
    evaluate::{Evaluated, Sample, View},
    history::{Histories, History},
    model::Model,
    plan::Plan,
};
use kyubi_core::{
    Envelope, LogId, Record, RecordRef,
    channel::ScalarValue,
    context_rows::Snapshot,
    rules::{AsOf, Finite, InputLineage, RulesRecord, TimeSource, Value, lineage_digest},
};
use kyubi_rules_lang::pack::{Pack, Unit};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub(crate) struct Dated<T> {
    pub at: i64,
    pub reference: RecordRef,
    pub value: T,
}
#[derive(Debug, Clone, Default)]
pub(crate) struct World {
    pub histories: Histories,
    pub snapshots: Vec<Dated<Snapshot>>,
    pub packs: Vec<Dated<Pack>>,
    pub settings: BTreeMap<String, Vec<Dated<Value>>>,
    pub merged: u64,
    pub history_start: Option<i64>,
    pub indexed: BTreeSet<(String, kyubi_core::Hash32)>,
    pub points: BTreeMap<(String, kyubi_core::Hash32, String, String), Option<crate::model::Point>>,
    pub members: BTreeMap<(String, String), Vec<String>>,
    pub subscriptions: BTreeMap<(String, String), BTreeSet<(String, String)>>,
}
fn current<T>(rows: &[Dated<T>], at: i64) -> Option<&Dated<T>> {
    rows.iter().filter(|r| r.at <= at).max_by_key(|r| r.at)
}
impl World {
    pub fn snapshot(&self, at: i64) -> Option<&Dated<Snapshot>> {
        current(&self.snapshots, at)
    }
    pub fn pack(&self, at: i64) -> Option<&Dated<Pack>> {
        current(&self.packs, at)
    }
    pub fn setting(&self, name: &str, at: i64) -> Value {
        self.settings
            .get(name)
            .and_then(|v| current(v, at))
            .map(|r| r.value.clone())
            .unwrap_or(Value::Unknown)
    }
    pub fn apply(
        &mut self,
        log: &LogId,
        envelope: &Envelope,
        now: i64,
        policy: &crate::plan::Policy,
    ) -> Result<(), crate::runtime::Error> {
        self.merged = self
            .merged
            .checked_add(1)
            .ok_or(crate::runtime::Error::Order)?;
        let reference = RecordRef {
            log: log.clone(),
            seq: envelope.id(),
        };
        match envelope.record() {
            Record::RawPayload(raw) => {
                let value = match raw.channel.encoding.decode_scalar(raw.payload.as_bytes()) {
                    Some(ScalarValue::Signed(v)) => Value::Integer(v, String::new()),
                    Some(ScalarValue::Unsigned(v)) => i64::try_from(v)
                        .map(|v| Value::Integer(v, String::new()))
                        .unwrap_or(Value::Unknown),
                    Some(ScalarValue::Float32(v)) => Finite::new(f64::from(v))
                        .map(|v| Value::Quantity(v, String::new()))
                        .unwrap_or(Value::Unknown),
                    Some(ScalarValue::Float64(v)) => Finite::new(v)
                        .map(|v| Value::Quantity(v, String::new()))
                        .unwrap_or(Value::Unknown),
                    Some(ScalarValue::Boolean(v)) => Value::Bool(v),
                    None => Value::Unknown,
                };
                self.histories
                    .entry(raw.channel.id().to_string())
                    .or_default()
                    .push(
                        log,
                        envelope,
                        value,
                        policy.max_source_skew,
                        self.merged,
                        policy.samples_per_rule,
                    )?;
            }
            Record::DataGap(g) => self
                .histories
                .entry(g.channel.to_string())
                .or_default()
                .push(
                    log,
                    envelope,
                    Value::Unknown,
                    policy.max_source_skew,
                    self.merged,
                    policy.samples_per_rule,
                )?,
            Record::ContextSnapshot(s) => self.snapshots.push(Dated {
                at: s.valid_from,
                reference,
                value: s.clone(),
            }),
            Record::Rules(RulesRecord::SettingsRevision(s)) => {
                for entry in &s.entries {
                    self.settings
                        .entry(entry.name.clone())
                        .or_default()
                        .push(Dated {
                            at: entry.effective_from.max(now),
                            reference: reference.clone(),
                            value: entry.value.clone(),
                        });
                }
            }
            Record::Rules(RulesRecord::RulesPackRevision(p)) => {
                let mut pack = Pack {
                    edition: p.edition.clone(),
                    ..Pack::default()
                };
                for u in &p.units {
                    pack.units.insert(
                        u.code.clone(),
                        Unit {
                            dimension: u.dimension.clone(),
                            factor: u.factor.get(),
                            offset: u.offset.get(),
                            aliases: u.aliases.clone(),
                            display: None,
                        },
                    );
                }
                for u in &p.attribute_units {
                    pack.attribute_units
                        .entry(u.kind.clone())
                        .or_default()
                        .insert(u.attribute.clone(), u.unit.clone());
                }
                for s in &p.state_maps {
                    pack.state_maps
                        .entry(s.kind.clone())
                        .or_default()
                        .entry(s.measure.clone())
                        .or_default()
                        .insert(s.raw.clone(), s.state.clone());
                }
                for v in &p.kind_values {
                    let value = match &v.value {
                        Value::Integer(n, u) => serde_json::Value::String(format!("{n} {u}")),
                        Value::Quantity(n, u) => {
                            serde_json::Value::String(format!("{} {u}", n.get()))
                        }
                        Value::Bool(v) => serde_json::Value::Bool(*v),
                        Value::Text(v) => serde_json::Value::String(v.clone()),
                        _ => {
                            return Err(crate::runtime::Error::Evidence(
                                "invalid kind value".into(),
                            ));
                        }
                    };
                    pack.kind_values
                        .entry(v.kind.clone())
                        .or_default()
                        .insert(v.attribute.clone(), value);
                }
                pack.validate()?;
                self.packs.push(Dated {
                    at: now,
                    reference,
                    value: pack,
                });
            }
            _ => {}
        }
        Ok(())
    }
    pub fn prune(&mut self, cutoff: i64) {
        for history in self.histories.values_mut() {
            history.retain_since(cutoff);
        }
        fn retain<T>(values: &mut Vec<Dated<T>>, cutoff: i64) {
            let keep = values
                .iter()
                .enumerate()
                .filter(|(_, r)| r.at < cutoff)
                .max_by_key(|(_, r)| r.at)
                .map(|(i, _)| i);
            let mut i = 0;
            values.retain(|r| {
                let yes = r.at >= cutoff || Some(i) == keep;
                i += 1;
                yes
            });
        }
        retain(&mut self.snapshots, cutoff);
        retain(&mut self.packs, cutoff);
        let versions = self
            .snapshots
            .iter()
            .map(|s| s.value.version.clone())
            .collect::<BTreeSet<_>>();
        self.indexed.retain(|(v, _)| versions.contains(v));
        self.points.retain(|(v, _, _, _), _| versions.contains(v));
        self.members.retain(|(v, _), _| versions.contains(v));
        self.subscriptions.retain(|(v, _), _| versions.contains(v));
        for values in self.settings.values_mut() {
            retain(values, cutoff);
        }
    }
}
pub(crate) struct InstanceView<'a> {
    pub world: &'a World,
    pub plan: &'a Plan,
    pub model: &'a dyn Model,
    pub instance: String,
    pub pack: &'a Pack,
    pub chained: &'a BTreeMap<(String, String, String), kyubi_core::rules::RuleResult>,
    pub window: Option<&'a kyubi_core::rules::WindowKey>,
    pub chained_refs: &'a BTreeMap<(kyubi_core::Hash32, u32), (RecordRef, kyubi_core::Hash32)>,
}
impl InstanceView<'_> {
    fn point(&self, input: &crate::plan::Input, at: i64) -> Option<crate::model::Point> {
        let snapshot = &self.world.snapshot(at)?.value;
        let name = self
            .plan
            .inputs
            .iter()
            .find(|(_, v)| std::ptr::eq(*v, input))
            .map(|(n, _)| n)?;
        if let Some(point) = self.world.points.get(&(
            snapshot.version.clone(),
            self.plan.definition,
            self.instance.clone(),
            name.clone(),
        )) {
            return point.clone();
        }
        resolve_point(self.model, snapshot, self.plan, &self.instance, input)
    }
    pub fn chained_result(
        &self,
        input: &crate::plan::Input,
        at: i64,
    ) -> Option<&kyubi_core::rules::RuleResult> {
        let rule = input.of["result"].as_str()?;
        let selector = input.of["instance"].as_str()?;
        let instance = if matches!(selector, "this" | "all") {
            self.instance.clone()
        } else {
            let path = selector.strip_prefix("this.")?;
            let snapshot = &self.world.snapshot(at)?.value;
            self.model.thing(
                snapshot,
                &self.instance,
                &path.split('.').map(str::to_owned).collect::<Vec<_>>(),
            )?
        };
        self.chained
            .iter()
            .filter(|((r, i, _), v)| {
                r == rule
                    && i == &instance
                    && v.event_time <= at
                    && self.window.is_none_or(|w| w == &v.window)
            })
            .max_by_key(|(_, v)| (v.event_time, v.revision))
            .map(|(_, v)| v)
    }
    pub fn upstream_final(
        &self,
        at: i64,
        cost: &mut usize,
    ) -> Result<bool, crate::evaluate::Error> {
        for input in self
            .plan
            .inputs
            .values()
            .filter(|i| i.of.get("result").is_some())
        {
            if self.plan.across && input.of["instance"] == "all" {
                for member in self.members(at, cost)? {
                    let view = InstanceView {
                        instance: member.member_name().unwrap_or("").into(),
                        ..self.clone_view()
                    };
                    if !view
                        .chained_result(input, at)
                        .is_some_and(|r| r.final_result)
                    {
                        return Ok(false);
                    }
                }
            } else if !self
                .chained_result(input, at)
                .is_some_and(|r| r.final_result)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn clone_view(&self) -> InstanceView<'_> {
        InstanceView {
            world: self.world,
            plan: self.plan,
            model: self.model,
            instance: self.instance.clone(),
            pack: self.pack,
            chained: self.chained,
            window: self.window,
            chained_refs: self.chained_refs,
        }
    }
    pub fn unavailable_members(
        &self,
        at: i64,
        cost: &mut usize,
    ) -> Result<Vec<String>, crate::evaluate::Error> {
        let mut unavailable = Vec::new();
        for member in self.members(at, cost)? {
            if self
                .plan
                .inputs
                .keys()
                .any(|name| !member.value(name, at).complete())
            {
                unavailable.push(member.member_name().unwrap_or("").into());
            }
        }
        Ok(unavailable)
    }
    fn history(
        &self,
        input: &crate::plan::Input,
        at: i64,
    ) -> Option<(&History, crate::model::Point)> {
        let point = self.point(input, at)?;
        Some((self.world.histories.get(&point.channel)?, point))
    }
    fn converted(&self, value: Evaluated, from: &str, to: &str, at: i64) -> Evaluated {
        let pack = self.world.pack(at).map(|r| &r.value).unwrap_or(self.pack);
        let converted = match value.value {
            Value::Integer(v, _) if from == to => Value::Integer(v, to.into()),
            Value::Integer(v, _) => pack
                .convert(v as f64, from, to)
                .map(|n| Value::Quantity(n, to.into()))
                .unwrap_or(Value::Unknown),
            Value::Quantity(v, _) => pack
                .convert(v.get(), from, to)
                .map(|n| Value::Quantity(n, to.into()))
                .unwrap_or(Value::Unknown),
            other => other,
        };
        Evaluated {
            value: converted,
            quality: value.quality,
        }
    }
    pub fn lineage(&self, start: i64, end: i64) -> Vec<InputLineage> {
        let mut result = Vec::new();
        for (name, input) in &self.plan.inputs {
            if input.of.get("result").is_some() {
                if let Some(upstream) = self.chained_result(input, end)
                    && let Some((reference, hash)) = self
                        .chained_refs
                        .get(&(upstream.result_key, upstream.revision))
                {
                    result.push(InputLineage {
                        name: name.clone(),
                        log: reference.log.clone(),
                        first_seq: reference.seq.get(),
                        last_seq: reference.seq.get(),
                        count: 1,
                        time_source: TimeSource::Wall,
                        digest: lineage_digest(&[*hash]),
                    });
                }
                continue;
            }
            let Some((history, _)) = self.history(input, end) else {
                continue;
            };
            let mut logs: BTreeMap<LogId, Vec<&crate::history::Reading>> = BTreeMap::new();
            for reading in history
                .readings()
                .iter()
                .filter(|r| r.at >= start && r.at <= end)
            {
                logs.entry(reading.reference.log.clone())
                    .or_default()
                    .push(reading);
            }
            if logs.is_empty()
                && let Some(r) = history
                    .readings()
                    .iter()
                    .filter(|r| r.at <= end)
                    .max_by_key(|r| (r.at, r.order))
            {
                logs.entry(r.reference.log.clone()).or_default().push(r);
            }
            for (log, rows) in logs {
                let Some(first) = rows.first() else {
                    continue;
                };
                let Some(last) = rows.last() else {
                    continue;
                };
                let source = if rows.iter().all(|r| r.time_source == first.time_source) {
                    first.time_source
                } else {
                    TimeSource::Mixed
                };
                result.push(InputLineage {
                    name: name.clone(),
                    log,
                    first_seq: first.reference.seq.get(),
                    last_seq: last.reference.seq.get(),
                    count: rows.len() as u64,
                    time_source: source,
                    digest: lineage_digest(&rows.iter().map(|r| r.hash).collect::<Vec<_>>()),
                });
            }
        }
        result
    }
    pub fn as_of(&self, at: i64) -> Vec<AsOf> {
        let mut values = BTreeMap::new();
        if let Some(s) = self.world.snapshot(at) {
            values.insert("context".into(), s.reference.clone());
        }
        if let Some(p) = self.world.pack(at) {
            values.insert("rules_pack".into(), p.reference.clone());
        }
        for (name, settings) in &self.world.settings {
            if let Some(s) = current(settings, at) {
                values.insert(format!("settings.{name}"), s.reference.clone());
            }
        }
        values
            .into_iter()
            .map(|(name, reference)| AsOf { name, reference })
            .collect()
    }
}
impl View for InstanceView<'_> {
    fn history_start(&self) -> Option<i64> {
        self.world.history_start
    }
    fn member_name(&self) -> Option<&str> {
        Some(&self.instance)
    }
    fn members(
        &self,
        at: i64,
        cost: &mut usize,
    ) -> Result<Vec<Box<dyn View + '_>>, crate::evaluate::Error> {
        let Some(snapshot) = self.world.snapshot(at) else {
            return Ok(Vec::new());
        };
        let mut members: Vec<Box<dyn View>> = Vec::new();
        for instance in self.model.instances(&snapshot.value, &self.plan.kind) {
            *cost = cost.checked_sub(1).ok_or(crate::evaluate::Error::Cost)?;
            let view = InstanceView {
                world: self.world,
                plan: self.plan,
                model: self.model,
                instance,
                pack: self.pack,
                chained: self.chained,
                window: self.window,
                chained_refs: self.chained_refs,
            };
            if let Some(selector) = &self.plan.selector {
                let selector = expand(selector, &self.plan.lets, cost)?;
                if crate::evaluate::evaluate(&selector, &view, self.pack, at, cost)?.truth()
                    != kyubi_core::rules::Truth::True
                {
                    continue;
                }
            }
            members.push(Box::new(view));
        }
        Ok(members)
    }
    fn value(&self, name: &str, at: i64) -> Evaluated {
        if let Some(n) = name.strip_prefix("settings.") {
            return Evaluated::good(self.world.setting(n, at));
        }
        if let Some(n) = name.strip_prefix("binding.") {
            return self
                .plan
                .bindings
                .get(n)
                .cloned()
                .map(Evaluated::good)
                .unwrap_or_else(Evaluated::unknown);
        }
        if let Some(path) = name.strip_prefix("this.") {
            let value = self
                .world
                .snapshot(at)
                .map(|s| {
                    self.model.attribute(
                        &s.value,
                        &self.instance,
                        path,
                        self.world.pack(at).map(|p| &p.value).unwrap_or(self.pack),
                    )
                })
                .unwrap_or(Value::Unknown);
            return Evaluated::good(if value == Value::Unknown {
                self.world.setting(path, at)
            } else {
                value
            });
        }
        let Some(input) = self.plan.inputs.get(name) else {
            return Evaluated::unknown();
        };
        if input.of.get("result").is_some() {
            return self
                .chained_result(input, at)
                .map(|r| {
                    let value = if r.complete && at.saturating_sub(r.event_time) <= input.hold {
                        r.value.clone()
                    } else {
                        Value::Unknown
                    };
                    let from = match &value {
                        Value::Integer(_, u) | Value::Quantity(_, u) => u.clone(),
                        _ => input.unit.clone(),
                    };
                    self.converted(
                        Evaluated {
                            value,
                            quality: r.quality,
                        },
                        &from,
                        &input.unit,
                        at,
                    )
                })
                .unwrap_or_else(Evaluated::unknown);
        }
        let Some((history, point)) = self.history(input, at) else {
            return Evaluated::unknown();
        };
        if let Some(reading) = history
            .readings()
            .iter()
            .filter(|r| r.at <= at)
            .max_by_key(|r| (r.at, r.order))
            && self
                .point(input, reading.at)
                .is_none_or(|p| p.channel != point.channel)
        {
            return Evaluated::unknown();
        }
        self.converted(
            history.value(at, input.hold, input.uncertain),
            &point.unit,
            &input.unit,
            at,
        )
    }
    fn ordered_value(&self, name: &str, at: i64, order: u64) -> Evaluated {
        let Some(input) = self.plan.inputs.get(name) else {
            return self.value(name, at);
        };
        let Some((history, point)) = self.history(input, at) else {
            return self.value(name, at);
        };
        self.converted(
            history.value_at_order(at, input.hold, input.uncertain, order),
            &point.unit,
            &input.unit,
            at,
        )
    }
    fn samples(&self, name: &str, start: i64, end: i64) -> Vec<Sample> {
        let Some(input) = self.plan.inputs.get(name) else {
            return Vec::new();
        };
        let mut channels = BTreeSet::new();
        for time in std::iter::once(start).chain(std::iter::once(end)).chain(
            self.world
                .snapshots
                .iter()
                .filter(|s| s.at >= start && s.at <= end)
                .map(|s| s.at),
        ) {
            if let Some(point) = self.point(input, time) {
                channels.insert(point.channel);
            }
        }
        let mut samples = Vec::new();
        for channel in channels {
            if let Some(history) = self.world.histories.get(&channel) {
                for mut sample in history.samples(start, end, input.uncertain) {
                    if let Some(point) = self.point(input, sample.at)
                        && point.channel == channel
                    {
                        sample.value =
                            self.converted(sample.value, &point.unit, &input.unit, sample.at);
                        samples.push(sample);
                    }
                }
            }
        }
        samples.sort_by_key(|s| s.order);
        samples
    }
    fn boundaries(&self, start: i64, end: i64) -> Vec<i64> {
        let mut times = Vec::new();
        for input in self.plan.inputs.values() {
            if let Some((history, _)) = self.history(input, end) {
                times.extend(history.boundaries(start, end, input.hold));
            }
        }
        times.extend(
            self.world
                .settings
                .values()
                .flat_map(|v| v.iter())
                .map(|r| r.at)
                .filter(|t| *t >= start && *t <= end),
        );
        times
    }
    fn window(&self, name: &str, at: i64) -> Option<(i64, i64)> {
        let w = self.plan.windows.get(name)?;
        Some((at.checked_sub(w.span)?, at))
    }
    fn counter(&self, name: &str) -> Option<(Value, Value)> {
        self.plan.inputs.get(name)?.counter.clone()
    }
    fn state(&self, name: &str, value: &Value) -> Option<String> {
        self.state_at(
            name,
            value,
            self.window
                .and_then(|w| match w {
                    kyubi_core::rules::WindowKey::Span(_, end) => Some(*end),
                    _ => None,
                })
                .unwrap_or(0),
        )
    }
    fn state_at(&self, name: &str, value: &Value, at: i64) -> Option<String> {
        let input = self.plan.inputs.get(name)?;
        let point = self.point(input, at)?;
        let raw = match value {
            Value::Text(v) => v.clone(),
            Value::Bool(v) => v.to_string(),
            Value::Integer(v, _) => v.to_string(),
            Value::Quantity(v, _) => v.get().to_string(),
            _ => return None,
        };
        self.world
            .pack(at)
            .map(|p| &p.value)
            .unwrap_or(self.pack)
            .state_maps
            .get(&point.kind)?
            .get(&point.measure)?
            .get(&raw)
            .cloned()
    }
}
/// Inline checked lets so temporal functions evaluate their operands at each historical time.
pub(crate) fn expand(
    expression: &kyubi_rules_lang::expression::Expression,
    lets: &[(String, kyubi_rules_lang::expression::Expression)],
    budget: &mut usize,
) -> Result<kyubi_rules_lang::expression::Expression, crate::evaluate::Error> {
    use kyubi_rules_lang::expression::Expression;
    *budget = budget.checked_sub(1).ok_or(crate::evaluate::Error::Cost)?;
    Ok(match expression {
        Expression::Atom(name) => {
            if let Some((index, (_, expr))) = lets.iter().enumerate().find(|(_, (n, _))| n == name)
            {
                expand(expr, &lets[..index], budget)?
            } else {
                expression.clone()
            }
        }
        Expression::Unary(op, e) => {
            Expression::Unary(op.clone(), Box::new(expand(e, lets, budget)?))
        }
        Expression::Binary(op, a, b) => Expression::Binary(
            op.clone(),
            Box::new(expand(a, lets, budget)?),
            Box::new(expand(b, lets, budget)?),
        ),
        Expression::Call(name, args) => Expression::Call(
            name.clone(),
            args.iter()
                .map(|(n, e)| Ok((n.clone(), expand(e, lets, budget)?)))
                .collect::<Result<_, crate::evaluate::Error>>()?,
        ),
    })
}

pub(crate) fn resolve_point(
    model: &dyn Model,
    snapshot: &Snapshot,
    plan: &Plan,
    instance: &str,
    input: &crate::plan::Input,
) -> Option<crate::model::Point> {
    let of = input.of.as_str()?;
    let (root, mut path) = if let Some(path) = of.strip_prefix("this") {
        (
            instance.to_owned(),
            path.trim_start_matches('.')
                .split('.')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
    } else {
        let name = of.strip_prefix("binding.")?;
        let Value::Thing(id) = plan.bindings.get(name)? else {
            return None;
        };
        (id.clone(), Vec::new())
    };
    path.extend(input.path.clone());
    let owner = model.thing(snapshot, &root, &path)?;
    model.point(snapshot, &owner, input.measure.as_deref()?, &input.sort)
}
