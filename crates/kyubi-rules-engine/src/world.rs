//! Effective-dated, bounded evidence projections consumed by every evaluation mode.
use crate::{
    evaluate::{Evaluated, Sample, View},
    history::{Histories, History},
    model::Model,
    plan::Plan,
};
use kyubi_context_contract::context_rows::Snapshot;
use kyubi_core::{Envelope, LogId, Record, RecordRef, ScalarValue};
use kyubi_rules_contract::rules::{
    AsOf, Finite, InputLineage, RulesRecord, TimeSource, Value, lineage_digest,
};
use kyubi_rules_lang::pack::{Pack, Unit};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub(crate) struct Dated<T> {
    pub at: i64,
    pub reference: RecordRef,
    pub value: T,
}
/// The read side of one plan (CQRS): the model graph's answers for one context version,
/// asked once when the plan is indexed. A row per thing the plan applies to, a column per
/// input; inside evaluation everything is a position. Derived and in memory only: rebuilt
/// from the graph, never stored. Immutable once built; a new version is a new table, added
/// beside the old one, so an evaluation holding a table never sees half of a change.
#[derive(Debug)]
pub(crate) struct PlanTable {
    /// The context (graph) version this table answers for: its stamp.
    pub version: String,
    /// Row of each thing (used only at the edges: records, checkpoints).
    pub rows: BTreeMap<String, u32>,
    columns: usize,
    cells: Vec<Option<Cell>>,
    /// The member list the rows were built from; rows are its positions when it had no
    /// repeated names.
    members: Option<std::sync::Arc<Vec<String>>>,
}
/// One input of one thing: its point and the number of its channel.
#[derive(Debug)]
pub(crate) struct Cell {
    /// Shared by every plan's table of the same version that reads this point.
    pub point: std::sync::Arc<crate::model::Point>,
    pub channel: u32,
}
impl PlanTable {
    pub fn new(version: String, columns: usize) -> Self {
        Self {
            version,
            rows: BTreeMap::new(),
            columns,
            cells: Vec::new(),
            members: None,
        }
    }
    /// Record the member list the rows follow.
    pub fn follows(&mut self, members: std::sync::Arc<Vec<String>>) {
        self.members = Some(members);
    }
    /// Whether row `i` is position `i` of exactly this member list.
    pub fn aligned(&self, members: &std::sync::Arc<Vec<String>>) -> bool {
        self.members
            .as_ref()
            .is_some_and(|m| std::sync::Arc::ptr_eq(m, members) && self.rows.len() == m.len())
    }
    /// Append a row: one cell per input, in the plan's input order.
    pub fn push(&mut self, instance: String, cells: Vec<Option<Cell>>) {
        if self.rows.contains_key(&instance) {
            return;
        }
        let row = u32::try_from(self.rows.len()).unwrap_or(u32::MAX);
        self.rows.insert(instance, row);
        self.cells.extend(cells);
    }
    pub fn cell(&self, row: u32, column: usize) -> Option<&Cell> {
        self.cells
            .get(row as usize * self.columns + column)
            .and_then(Option::as_ref)
    }
}
/// Points shared across a version's tables, by channel number (distinct points of one
/// channel, rare, are kept apart).
pub(crate) type SharedPoints =
    BTreeMap<String, BTreeMap<u32, Vec<std::sync::Arc<crate::model::Point>>>>;
/// Read tables by context version, then plan definition.
pub(crate) type Tables = BTreeMap<String, BTreeMap<kyubi_core::Hash32, std::sync::Arc<PlanTable>>>;
/// Captured members of each kind, by snapshot version.
type Members = BTreeMap<(String, String), std::sync::Arc<Vec<String>>>;
type Subscriptions = BTreeMap<(String, String), BTreeSet<(String, String)>>;
#[derive(Debug, Clone, Default)]
pub(crate) struct World {
    pub histories: Histories,
    // Evidence positions provide bounded range lookups for action wall-time mapping.
    pub reading_times: BTreeMap<LogId, BTreeMap<u64, (i64, u64, i64)>>,
    pub snapshots: std::sync::Arc<Vec<Dated<Snapshot>>>,
    pub packs: std::sync::Arc<Vec<Dated<Pack>>>,
    pub settings: BTreeMap<String, Vec<Dated<Value>>>,
    pub merged: u64,
    pub history_start: Option<i64>,
    pub indexed: std::sync::Arc<BTreeSet<(String, kyubi_core::Hash32)>>,
    pub tables: std::sync::Arc<Tables>,
    pub shared_points: std::sync::Arc<SharedPoints>,
    pub members: std::sync::Arc<Members>,
    pub subscriptions: std::sync::Arc<Subscriptions>,
    /// While a tick is open: what it changed in `reading_times`, to undo it without a copy.
    pub(crate) times_journal: Option<Vec<TimesChange>>,
}
/// One change of `reading_times` in an open tick.
#[derive(Debug, Clone)]
pub(crate) enum TimesChange {
    /// Set; with what it held before.
    Set(LogId, u64, Option<(i64, u64, i64)>),
    /// Pruned, with what it held.
    Pruned(LogId, u64, (i64, u64, i64)),
}
impl World {
    /// Start keeping what a tick changes in the reading times.
    pub(crate) fn begin_times(&mut self) {
        self.times_journal = Some(Vec::new());
    }
    /// The tick is sealed.
    pub(crate) fn commit_times(&mut self) {
        self.times_journal = None;
    }
    /// Undo what the tick changed in the reading times, newest first.
    pub(crate) fn rollback_times(&mut self) {
        for change in self
            .times_journal
            .take()
            .unwrap_or_default()
            .into_iter()
            .rev()
        {
            match change {
                TimesChange::Set(log, seq, before) => {
                    let times = self.reading_times.entry(log.clone()).or_default();
                    match before {
                        Some(value) => {
                            times.insert(seq, value);
                        }
                        None => {
                            times.remove(&seq);
                            if times.is_empty() {
                                self.reading_times.remove(&log);
                            }
                        }
                    }
                }
                TimesChange::Pruned(log, seq, value) => {
                    self.reading_times
                        .entry(log)
                        .or_default()
                        .insert(seq, value);
                }
            }
        }
    }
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
                let channel = raw.channel.id().to_string();
                self.histories.entry(&channel).push(
                    log,
                    envelope,
                    value,
                    policy.max_source_skew,
                    self.merged,
                    policy.samples_per_rule,
                )?;
                if let Some(reading) = self
                    .histories
                    .get(&channel)
                    .and_then(|h| h.readings().last())
                {
                    let before = self.reading_times.entry(log.clone()).or_default().insert(
                        envelope.id().get(),
                        (reading.at, reading.order, reading.wall),
                    );
                    if let Some(journal) = &mut self.times_journal {
                        journal.push(TimesChange::Set(log.clone(), envelope.id().get(), before));
                    }
                }
            }
            Record::DataGap(g) => self.histories.entry(&g.channel.to_string()).push(
                log,
                envelope,
                Value::Unknown,
                policy.max_source_skew,
                self.merged,
                policy.samples_per_rule,
            )?,
            Record::Unknown(_) if <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(&envelope.kind()) => {
                // The engine refuses a log whose records do not open where it reads it.
                if let Some(Ok(s)) = envelope.open::<kyubi_context_contract::context_rows::Snapshot>() {
                    std::sync::Arc::make_mut(&mut self.snapshots).push(Dated {
                        at: s.valid_from,
                        reference,
                        value: s,
                    })
                }
            }
            Record::Unknown(_) => match crate::rules_of(envelope.record()) {
                Some(RulesRecord::SettingsRevision(s)) => {
                    for entry in &s.entries {
                        if self
                            .settings
                            .get(&entry.name)
                            .is_some_and(|values| values.iter().any(|v| v.reference == reference))
                        {
                            continue;
                        }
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
                Some(RulesRecord::RulesPackRevision(p)) => {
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
                    std::sync::Arc::make_mut(&mut self.packs).push(Dated {
                        at: now,
                        reference,
                        value: pack,
                    });
                }
                _ => {}
            },
            _ => {}
        }
        Ok(())
    }
    pub fn prune(&mut self, cutoff: i64) {
        for history in self.histories.values_mut() {
            history.retain_since(cutoff);
        }
        // Borrowed log names: retention copies no text.
        let mut references = BTreeMap::<&LogId, BTreeSet<u64>>::new();
        for r in self.histories.values().flat_map(|h| h.readings()) {
            references
                .entry(&r.reference.log)
                .or_default()
                .insert(r.reference.seq.get());
        }
        let journal = &mut self.times_journal;
        self.reading_times.retain(|log, times| {
            let kept = references.get(log);
            times.retain(|seq, value| {
                let keep = kept.is_some_and(|k| k.contains(seq));
                if !keep && let Some(journal) = journal.as_mut() {
                    journal.push(TimesChange::Pruned(log.clone(), *seq, *value));
                }
                keep
            });
            !times.is_empty()
        });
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
        let snapshots_changed = self.snapshots.iter().filter(|s| s.at < cutoff).count() > 1;
        if snapshots_changed {
            retain(std::sync::Arc::make_mut(&mut self.snapshots), cutoff);
        }
        if self.packs.iter().filter(|s| s.at < cutoff).count() > 1 {
            retain(std::sync::Arc::make_mut(&mut self.packs), cutoff);
        }
        if snapshots_changed {
            let versions = self
                .snapshots
                .iter()
                .map(|s| s.value.version.clone())
                .collect::<BTreeSet<_>>();
            std::sync::Arc::make_mut(&mut self.indexed).retain(|(v, _)| versions.contains(v));
            std::sync::Arc::make_mut(&mut self.tables).retain(|v, _| versions.contains(v));
            std::sync::Arc::make_mut(&mut self.shared_points).retain(|v, _| versions.contains(v));
            std::sync::Arc::make_mut(&mut self.members).retain(|(v, _), _| versions.contains(v));
            std::sync::Arc::make_mut(&mut self.subscriptions)
                .retain(|(v, _), _| versions.contains(v));
        }
        for values in self.settings.values_mut() {
            retain(values, cutoff);
        }
    }
}
pub(crate) struct InstanceView<'a> {
    pub world: &'a World,
    pub plan: &'a Plan,
    pub model: &'a dyn Model,
    pub instance: std::borrow::Cow<'a, str>,
    pub pack: &'a Pack,
    pub chained: &'a BTreeMap<(String, String, String), kyubi_rules_contract::rules::RuleResult>,
    pub window: Option<&'a kyubi_rules_contract::rules::WindowKey>,
    pub chained_refs: &'a BTreeMap<(kyubi_core::Hash32, u32), (RecordRef, kyubi_core::Hash32)>,
    /// This thing's row in the plan's read table, found once for the whole visit.
    pub row: Option<(&'a PlanTable, u32)>,
}
impl World {
    /// The read table of a plan for a context version.
    pub fn table(&self, version: &str, plan: &Plan) -> Option<&std::sync::Arc<PlanTable>> {
        self.tables.get(version)?.get(&plan.definition)
    }
    /// A thing's row in the read table in force at `at`.
    pub fn row(&self, plan: &Plan, instance: &str, at: i64) -> Option<(&PlanTable, u32)> {
        let table = self.table(&self.snapshot(at)?.value.version, plan)?;
        Some((table.as_ref(), *table.rows.get(instance)?))
    }
}
impl InstanceView<'_> {
    /// The read-table cell of an input at `at`: `Some(None)` when the table has the thing
    /// but no point, `None` when no table answers (then the graph is asked directly).
    fn cell(&self, input: &crate::plan::Input, at: i64) -> Option<Option<&Cell>> {
        let snapshot = &self.world.snapshot(at)?.value;
        let column = self
            .plan
            .inputs
            .values()
            .position(|v| std::ptr::eq(v, input))?;
        let (table, row) = match self.row {
            Some((table, row)) if table.version == snapshot.version => (table, row),
            _ => {
                let table = self.world.table(&snapshot.version, self.plan)?;
                (table.as_ref(), *table.rows.get(self.instance.as_ref())?)
            }
        };
        Some(table.cell(row, column))
    }
    fn point(
        &self,
        input: &crate::plan::Input,
        at: i64,
    ) -> Option<std::borrow::Cow<'_, crate::model::Point>> {
        if let Some(cell) = self.cell(input, at) {
            return cell.map(|c| std::borrow::Cow::Borrowed(c.point.as_ref()));
        }
        let snapshot = &self.world.snapshot(at)?.value;
        resolve_point(self.model, snapshot, self.plan, &self.instance, input)
            .map(std::borrow::Cow::Owned)
    }
    fn chained_instance(&self, input: &crate::plan::Input, at: i64) -> Option<String> {
        let selector = input.of["instance"].as_str()?;
        if matches!(selector, "this" | "all") {
            return Some(self.instance.to_string());
        }
        let path = selector.strip_prefix("this.")?;
        self.model.thing(
            &self.world.snapshot(at)?.value,
            &self.instance,
            &path.split('.').map(str::to_owned).collect::<Vec<_>>(),
        )
    }
    pub fn chained_result(
        &self,
        input: &crate::plan::Input,
        at: i64,
    ) -> Option<&kyubi_rules_contract::rules::RuleResult> {
        let rule = input.of["result"].as_str()?;
        let instance = self.chained_instance(input, at)?;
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
            row: self.row,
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
    ) -> Option<(&History, std::borrow::Cow<'_, crate::model::Point>)> {
        if let Some(cell) = self.cell(input, at) {
            let cell = cell?;
            return Some((
                self.world.histories.by_id(cell.channel)?,
                std::borrow::Cow::Borrowed(cell.point.as_ref()),
            ));
        }
        let point = self.point(input, at)?;
        Some((self.world.histories.get(&point.channel)?, point))
    }
    /// The first time after `now` at which any input's held value can change by time alone,
    /// or at which context, a pack or a setting becomes effective.
    pub fn next_change(&self, now: i64) -> i64 {
        let mut wake = i64::MAX;
        for input in self.plan.inputs.values() {
            if let Some((history, _)) = self.history(input, now) {
                wake = wake.min(history.next_change(now, input.hold));
            }
        }
        self.world
            .snapshots
            .iter()
            .map(|s| s.at)
            .chain(self.world.packs.iter().map(|s| s.at))
            .chain(self.world.settings.values().flatten().map(|s| s.at))
            .filter(|at| *at > now)
            .fold(wake, i64::min)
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
    /// The number of the channel an input reads at `at`, if it has any evidence.
    fn channel_id(&self, input: &crate::plan::Input, at: i64) -> Option<u32> {
        if let Some(cell) = self.cell(input, at) {
            return cell.map(|c| c.channel);
        }
        self.world.histories.id(&self.point(input, at)?.channel)
    }
    fn channels(&self, input: &crate::plan::Input, start: i64, end: i64) -> Vec<u32> {
        let mut channels = std::iter::once(start)
            .chain(std::iter::once(end))
            .chain(
                self.world
                    .snapshots
                    .iter()
                    .filter(|s| s.at >= start && s.at <= end)
                    .map(|s| s.at),
            )
            .filter_map(|at| self.channel_id(input, at))
            .collect::<Vec<_>>();
        channels.sort_unstable();
        channels.dedup();
        channels
    }
    pub fn lineage(&self, start: i64, end: i64) -> Vec<InputLineage> {
        let mut result = Vec::new();
        if self.plan.across && self.instance.is_empty() {
            if let Some(snapshot) = self.world.snapshot(end) {
                for instance in self.model.instances(&snapshot.value, &self.plan.kind) {
                    let member = InstanceView {
                        instance: instance.clone().into(),
                        ..self.clone_view()
                    };
                    for mut row in member.lineage(start, end) {
                        row.name = format!("{}[{}]", row.name, instance);
                        result.push(row);
                    }
                }
            }
            result.sort_by(|a, b| (&a.name, &a.log).cmp(&(&b.name, &b.log)));
            return result;
        }
        for (name, input) in &self.plan.inputs {
            if let Some(rule) = input.of["result"].as_str() {
                let Some(instance) = self.chained_instance(input, end) else {
                    continue;
                };
                let latest = self.chained_result(input, end);
                let mut rows = self
                    .chained
                    .iter()
                    .filter(|((r, i, _), v)| {
                        r == rule && i == &instance && v.event_time >= start && v.event_time <= end
                    })
                    .map(|(_, r)| r)
                    .chain(latest)
                    .filter_map(|r| self.chained_refs.get(&(r.result_key, r.revision)))
                    .collect::<Vec<_>>();
                rows.sort_by_key(|(reference, _)| reference.seq);
                rows.dedup_by_key(|(reference, _)| reference.seq);
                if let (Some((first, _)), Some((last, _))) = (rows.first(), rows.last()) {
                    result.push(InputLineage {
                        name: name.clone(),
                        log: first.log.clone(),
                        first_seq: first.seq.get(),
                        last_seq: last.seq.get(),
                        count: rows.len() as u64,
                        time_source: TimeSource::Wall,
                        digest: lineage_digest(
                            &rows.iter().map(|(_, hash)| *hash).collect::<Vec<_>>(),
                        ),
                    });
                }
                continue;
            }
            let mut logs: BTreeMap<LogId, Vec<(u64, kyubi_core::Hash32, TimeSource)>> =
                BTreeMap::new();
            let channels = self.channels(input, start, end);
            for channel in &channels {
                let Some(history) = self.world.histories.by_id(*channel) else {
                    continue;
                };
                let predecessor = history
                    .readings()
                    .iter()
                    .filter(|r| r.at < start)
                    .max_by_key(|r| (r.at, r.order));
                for reading in history
                    .readings()
                    .iter()
                    .filter(|r| r.at >= start && r.at <= end)
                    .chain(predecessor)
                {
                    if self
                        .channel_id(input, reading.at)
                        .is_some_and(|c| c == *channel)
                    {
                        logs.entry(reading.reference.log.clone())
                            .or_default()
                            .push((
                                reading.reference.seq.get(),
                                reading.hash,
                                reading.time_source,
                            ));
                    }
                }
            }
            for channel in &channels {
                if let Some(history) = self.world.histories.by_id(*channel) {
                    for gap in history
                        .gaps()
                        .iter()
                        .filter(|g| g.start <= end && g.end.is_none_or(|at| at >= start))
                    {
                        logs.entry(gap.reference.log.clone()).or_default().push((
                            gap.reference.seq.get(),
                            gap.hash,
                            TimeSource::Wall,
                        ));
                    }
                }
            }
            for rows in logs.values_mut() {
                rows.sort_by_key(|r| r.0);
                rows.dedup_by_key(|r| r.0);
            }
            for (log, rows) in logs {
                let Some(first) = rows.first() else {
                    continue;
                };
                let Some(last) = rows.last() else {
                    continue;
                };
                let source = if rows.iter().all(|r| r.2 == first.2) {
                    first.2
                } else {
                    TimeSource::Mixed
                };
                result.push(InputLineage {
                    name: name.clone(),
                    log,
                    first_seq: first.0,
                    last_seq: last.0,
                    count: rows.len() as u64,
                    time_source: source,
                    digest: lineage_digest(&rows.iter().map(|r| r.1).collect::<Vec<_>>()),
                });
            }
        }
        result
    }
    pub fn as_of(&self, start: i64, at: i64) -> Vec<AsOf> {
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
        let mut times = vec![start];
        times.extend(self.world.snapshots.iter().map(|s| s.at));
        times.extend(self.world.packs.iter().map(|s| s.at));
        times.extend(self.world.settings.values().flatten().map(|s| s.at));
        for time in times.into_iter().filter(|t| *t >= start && *t < at) {
            let references = self
                .world
                .snapshot(time)
                .map(|s| ("context".to_owned(), s.reference.clone()))
                .into_iter()
                .chain(
                    self.world
                        .pack(time)
                        .map(|s| ("rules_pack".to_owned(), s.reference.clone())),
                )
                .chain(self.world.settings.iter().filter_map(|(name, rows)| {
                    current(rows, time).map(|s| (format!("settings.{name}"), s.reference.clone()))
                }));
            for (name, reference) in references {
                if values.get(&name) != Some(&reference) {
                    values.insert(
                        format!("{name}@{}:{}", reference.log, reference.seq),
                        reference,
                    );
                }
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
                instance: instance.into(),
                pack: self.pack,
                chained: self.chained,
                window: self.window,
                chained_refs: self.chained_refs,
                row: None,
            };
            if let Some(selector) = &self.plan.selector {
                let selector = expand(selector, &self.plan.lets, cost, self.plan.expression_depth)?;
                if crate::evaluate::evaluate(&selector, &view, self.pack, at, cost)?.truth()
                    != kyubi_rules_contract::rules::Truth::True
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
        if let Some(rule) = input.of["result"].as_str() {
            let Some(instance) = self.chained_instance(input, end) else {
                return Vec::new();
            };
            let mut samples = self
                .chained
                .iter()
                .filter(|((r, i, _), v)| {
                    r == rule && i == &instance && v.event_time >= start && v.event_time <= end
                })
                .filter_map(|(_, r)| {
                    let (reference, _) = self.chained_refs.get(&(r.result_key, r.revision))?;
                    let value = if r.complete
                        && (input.uncertain
                            || r.quality != kyubi_rules_contract::rules::Quality::Uncertain)
                    {
                        r.value.clone()
                    } else {
                        Value::Unknown
                    };
                    let from = match &value {
                        Value::Integer(_, u) | Value::Quantity(_, u) => u.as_str(),
                        _ => input.unit.as_str(),
                    }
                    .to_owned();
                    Some(Sample {
                        at: r.event_time,
                        order: reference.seq.get(),
                        value: self.converted(
                            Evaluated {
                                value,
                                quality: r.quality,
                            },
                            &from,
                            &input.unit,
                            r.event_time,
                        ),
                    })
                })
                .collect::<Vec<_>>();
            samples.sort_by_key(|s| s.order);
            return samples;
        }
        let channels = self.channels(input, start, end);
        let mut samples = Vec::new();
        for channel in channels {
            if let Some(history) = self.world.histories.by_id(channel) {
                for mut sample in history.samples(start, end, input.uncertain) {
                    if self.channel_id(input, sample.at) == Some(channel)
                        && let Some(point) = self.point(input, sample.at)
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
            for channel in self.channels(input, start, end) {
                if let Some(history) = self.world.histories.by_id(channel) {
                    times.extend(history.boundaries(start, end, input.hold));
                }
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
        times.extend(
            self.world
                .snapshots
                .iter()
                .map(|s| s.at)
                .chain(self.world.packs.iter().map(|s| s.at))
                .filter(|t| *t >= start && *t <= end),
        );
        times.sort_unstable();
        times.dedup();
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
                    kyubi_rules_contract::rules::WindowKey::Span(_, end) => Some(*end),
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
    depth: usize,
) -> Result<kyubi_rules_lang::expression::Expression, crate::evaluate::Error> {
    use kyubi_rules_lang::expression::Expression;
    let depth = depth.checked_sub(1).ok_or(crate::evaluate::Error::Cost)?;
    *budget = budget.checked_sub(1).ok_or(crate::evaluate::Error::Cost)?;
    Ok(match expression {
        Expression::Atom(name) => {
            if let Some((index, (_, expr))) = lets.iter().enumerate().find(|(_, (n, _))| n == name)
            {
                expand(expr, &lets[..index], budget, depth)?
            } else {
                expression.clone()
            }
        }
        Expression::Unary(op, e) => {
            Expression::Unary(op.clone(), Box::new(expand(e, lets, budget, depth)?))
        }
        Expression::Binary(op, a, b) => Expression::Binary(
            op.clone(),
            Box::new(expand(a, lets, budget, depth)?),
            Box::new(expand(b, lets, budget, depth)?),
        ),
        Expression::Call(name, args) => Expression::Call(
            name.clone(),
            args.iter()
                .map(|(n, e)| Ok((n.clone(), expand(e, lets, budget, depth)?)))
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

#[cfg(test)]
mod tests {
    use super::World;
    use std::sync::Arc;

    #[test]
    fn unchanged_indexes_are_shared_until_metadata_changes() {
        let mut world = World::default();
        Arc::make_mut(&mut world.snapshots).push(super::Dated {
            at: 0,
            reference: kyubi_core::RecordRef {
                log: kyubi_core::testing::sample_log(),
                seq: kyubi_core::SeqId::FIRST,
            },
            value: kyubi_context_contract::context_rows::Snapshot::new("captured".into(), 0),
        });
        Arc::make_mut(&mut world.indexed)
            .insert(("captured".into(), kyubi_core::Hash32::from_bytes([1; 32])));
        let mut transaction = world.clone();
        transaction.prune(1000);
        assert!(Arc::ptr_eq(&world.snapshots, &transaction.snapshots));
        assert!(Arc::ptr_eq(&world.tables, &transaction.tables));
        assert!(Arc::ptr_eq(
            &world.subscriptions,
            &transaction.subscriptions
        ));
        assert!(Arc::ptr_eq(&world.indexed, &transaction.indexed));
        Arc::make_mut(&mut transaction.indexed).clear();
        assert_eq!(world.indexed.len(), 1);
        assert!(transaction.indexed.is_empty());
    }
}
