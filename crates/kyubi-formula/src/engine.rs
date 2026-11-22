//! The formula engine over the sealed log, shaped for the engine bus as the maths engine: fed
//! sealed records one by one (`Feed`), its own state rebuilt from the log (the checkpoint is
//! the last record taken), results of its own kind handed out to whoever seals them (`take`),
//! a Look, a declared budget and health counters.
//!
//! Only what changes is computed: a reading marks the windows of the formulas that read its
//! input for the instances bound to it; a window is evaluated when event time passes its end
//! (plus the settle time), dependents after what they read; a window whose figure did not
//! change seals nothing. A late reading or a backfill into a closed window still kept reopens
//! that window and what depends on it; a changed figure is sealed again as a new revision.
use crate::pack::{Catalogue, Formula, InputKind, WINDOW, WINDOW_LENGTH};
use crate::records::{FormulaRecord, FormulaResult, Outcome};
use crate::settings::Settings;
use kyubi_core::{ChannelId, Envelope, LogId, Record, RecordRef};
use kyubi_rules_contract::rules::{Finite, Quality, TimeSource, Value};
use kyubi_rules_engine::evaluate::{self, Evaluated, Sample, View};
use kyubi_rules_engine::history::{Histories, History, Reading, project};
use kyubi_rules_lang::expression::Expression;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

/// Where an instance's input comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// A source channel's readings (and its sealed gaps).
    Channel(ChannelId),
    /// A fixed value in the input's unit (an ideal cycle time, a nameplate rating).
    Fixed(f64),
    /// A field of business records: records of this entity kind (and scope, when given), the
    /// field found by a JSON pointer (`/on_time`).
    Business {
        /// The record's scope, or any.
        scope: Option<String>,
        /// The record's entity kind.
        entity_kind: String,
        /// JSON pointer to the field.
        field: String,
        /// Only records whose fields (JSON pointer) hold these values (as text) feed it:
        /// a figure per customer is the same input filtered on `/customer`.
        filter: BTreeMap<String, String>,
    },
}

/// A machine, a line, a site: a name, its inputs and its members. The engine knows no levels.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Instance {
    /// Its name in results.
    pub name: String,
    /// Input name (a pack's) to where it comes from.
    pub inputs: BTreeMap<String, Source>,
    /// Instances an `over: things` aggregate reads.
    pub members: Vec<String>,
    /// What the model says about it (`work_centre = "line-1"`); names and values are data.
    pub attributes: BTreeMap<String, String>,
    /// A group: every other bound instance whose attributes hold all of these is a member too,
    /// found again whenever an instance is bound.
    pub members_where: BTreeMap<String, String>,
}

/// A binding refused; nothing of it is used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{instance}: {reason}")]
pub struct Unbound {
    /// The instance.
    pub instance: String,
    /// Why.
    pub reason: String,
}

/// What the engine holds at most, declared for the engine bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Instances bound at once.
    pub max_instances: usize,
    /// Input bindings in all.
    pub max_bindings: usize,
    /// Readings and gaps kept per bound input.
    pub samples_per_input: usize,
    /// Results waiting to be sealed.
    pub max_pending: usize,
    /// Work for one formula, one instance, one window.
    pub evaluation_cost: usize,
    /// Closed windows still correctable.
    pub windows_kept: u32,
}

/// Counters of what was not used, each said in the Look of what it touches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Health {
    /// Readings older than the windows kept: sealed, but too late to correct a figure.
    pub too_late: u64,
    /// Readings beyond `samples_per_input`: their windows are sealed as gaps.
    pub overflowed: u64,
    /// Results that waited for room in the pending queue (retried, not dropped).
    pub deferred: u64,
    /// Business records whose payload is not JSON.
    pub unreadable: u64,
    /// Backfills naming no gap kept here.
    pub refused_backfill: u64,
}

/// A formula for one instance as the Look shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// The formula's title.
    pub title: String,
    /// The latest sealed figure, with its window and revision.
    pub sealed: Option<FormulaResult>,
    /// The open window so far (start, event time now) and its running figure; provisional,
    /// never sealed as it is.
    pub open: Option<(i64, i64, Outcome)>,
}

/// One line of why a figure is what it is: an input or a formula it read, for which instance,
/// and what it was in the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Because {
    /// The input or formula, as the expression names it.
    pub name: String,
    /// Whose (the instance itself, or a member).
    pub of: String,
    /// What it was, in plain words: a value with its unit, readings in the window, or the gap's
    /// reason.
    pub what: String,
}

/// Why one figure is what it is (the formula design screen's breakdown).
#[derive(Debug, Clone, PartialEq)]
pub struct Explained {
    /// The window, start and end.
    pub from_ms: i64,
    /// End of the window (exclusive).
    pub to_ms: i64,
    /// The sealed figure, or (window not sealed yet) the figure computed now from what is kept.
    pub outcome: Outcome,
    /// Whether `outcome` is the sealed one.
    pub sealed: bool,
    /// What it read, at most `explain_items` lines.
    pub because: Vec<Because>,
    /// Lines beyond `explain_items`, counted.
    pub not_shown: usize,
}

#[derive(Debug, Clone)]
enum Bind {
    History(String),
    Fixed(f64),
}

#[derive(Debug, Clone, Default)]
struct Bound {
    inputs: BTreeMap<String, Bind>,
    /// Listed members and, for a group, every instance its `members_where` matches.
    members: Vec<String>,
    listed: Vec<String>,
    attributes: BTreeMap<String, String>,
    members_where: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
struct BusinessListener {
    scope: Option<String>,
    entity_kind: String,
    field: String,
    filter: BTreeMap<String, String>,
    key: String,
}

#[derive(Debug, Clone)]
struct Sealed {
    outcome: Outcome,
    revision: u32,
    result: FormulaResult,
}

type Key = (usize, String, i64);

/// The formula engine.
pub struct Formulas {
    catalogue: Arc<Catalogue>,
    settings: Settings,
    log: LogId,
    instances: BTreeMap<String, Bound>,
    parents: BTreeMap<String, BTreeSet<String>>,
    /// Channel id -> history keys of the inputs bound to it.
    channels: HashMap<ChannelId, Vec<String>>,
    business: Vec<BusinessListener>,
    /// History key -> (instance, input) reading it.
    listeners: HashMap<String, Vec<(String, String)>>,
    /// Input name -> formulas reading it.
    readers: BTreeMap<String, Vec<usize>>,
    histories: Histories,
    holds: HashMap<String, i64>,
    overflow: HashMap<String, (i64, i64)>,
    merged: u64,
    position: Option<u64>,
    watermark: Option<i64>,
    next_close: Vec<Option<i64>>,
    marks: BTreeSet<(usize, i64, String)>,
    sealed: BTreeMap<Key, Sealed>,
    results: VecDeque<FormulaRecord>,
    health: Health,
}

impl Formulas {
    /// The engine over a checked catalogue, following one log.
    pub fn new(catalogue: Arc<Catalogue>, settings: Settings, log: LogId) -> Self {
        let mut readers: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, f) in catalogue.formulas().iter().enumerate() {
            for input in &f.reads {
                readers.entry(input.clone()).or_default().push(i);
            }
        }
        let count = catalogue.formulas().len();
        Self {
            catalogue,
            settings,
            log,
            instances: BTreeMap::new(),
            parents: BTreeMap::new(),
            channels: HashMap::new(),
            business: Vec::new(),
            listeners: HashMap::new(),
            readers,
            histories: Histories::default(),
            holds: HashMap::new(),
            overflow: HashMap::new(),
            merged: 0,
            position: None,
            watermark: None,
            next_close: vec![None; count],
            marks: BTreeSet::new(),
            sealed: BTreeMap::new(),
            results: VecDeque::new(),
            health: Health::default(),
        }
    }

    /// Bind (or rebind) an instance: its inputs and members.
    ///
    /// # Errors
    /// An unknown input, an empty or self member, a fixed value for a state or not finite, a
    /// business field that is not a JSON pointer, or a cap of the settings passed.
    pub fn bind(&mut self, instance: Instance) -> Result<(), Unbound> {
        let fail = |reason: String| Unbound {
            instance: instance.name.clone(),
            reason,
        };
        if instance.name.is_empty() || instance.name.chars().count() > self.settings.name_chars {
            return Err(fail(format!(
                "a name of 1 to {} characters",
                self.settings.name_chars
            )));
        }
        if !self.instances.contains_key(&instance.name)
            && self.instances.len() >= self.settings.max_instances
        {
            return Err(fail(format!(
                "more than {} instances",
                self.settings.max_instances
            )));
        }
        if instance.members.len() > self.settings.max_members {
            return Err(fail(format!(
                "more than {} members",
                self.settings.max_members
            )));
        }
        if instance
            .members
            .iter()
            .any(|m| m.is_empty() || *m == instance.name)
        {
            return Err(fail("a member is another named instance".into()));
        }
        if instance.attributes.len() > self.settings.max_attributes
            || instance.members_where.len() > self.settings.max_attributes
        {
            return Err(fail(format!(
                "more than {} attributes or group keys",
                self.settings.max_attributes
            )));
        }
        if instance
            .attributes
            .iter()
            .chain(&instance.members_where)
            .any(|(k, v)| {
                k.is_empty()
                    || v.is_empty()
                    || k.chars().count() > self.settings.name_chars
                    || v.chars().count() > self.settings.name_chars
            })
        {
            return Err(fail(format!(
                "an attribute is a name and a value of 1 to {} characters",
                self.settings.name_chars
            )));
        }
        let others: usize = self
            .instances
            .iter()
            .filter(|(name, _)| **name != instance.name)
            .map(|(_, b)| b.inputs.len())
            .sum();
        if others + instance.inputs.len() > self.settings.max_bindings {
            return Err(fail(format!(
                "more than {} input bindings",
                self.settings.max_bindings
            )));
        }
        let mut bound = Bound {
            inputs: BTreeMap::new(),
            members: instance.members.clone(),
            listed: instance.members.clone(),
            attributes: instance.attributes.clone(),
            members_where: instance.members_where.clone(),
        };
        for (name, source) in &instance.inputs {
            let Some(input) = self.catalogue.input(name) else {
                return Err(fail(format!("no pack has an input {name}")));
            };
            let bind = match source {
                Source::Fixed(v) => {
                    if !v.is_finite() || matches!(input.kind, InputKind::State(_)) {
                        return Err(fail(format!(
                            "{name}: a fixed value is a finite number of a number input"
                        )));
                    }
                    Bind::Fixed(*v)
                }
                Source::Channel(id) => Bind::History(format!("c\0{id}\0{name}")),
                Source::Business {
                    scope,
                    entity_kind,
                    field,
                    filter,
                } => {
                    if !field.starts_with('/') || entity_kind.is_empty() {
                        return Err(fail(format!(
                            "{name}: a business field names an entity kind and a JSON pointer"
                        )));
                    }
                    if filter.len() > self.settings.max_filters
                        || filter.iter().any(|(pointer, value)| {
                            !pointer.starts_with('/')
                                || value.is_empty()
                                || value.chars().count() > self.settings.name_chars
                        })
                    {
                        return Err(fail(format!(
                            "{name}: at most {} filters, each a JSON pointer and a value of 1 to {} characters",
                            self.settings.max_filters, self.settings.name_chars
                        )));
                    }
                    let mut key = format!(
                        "b\0{}\0{entity_kind}\0{field}",
                        scope.as_deref().unwrap_or("")
                    );
                    for (pointer, value) in filter {
                        key.push('\u{1}');
                        key.push_str(pointer);
                        key.push('=');
                        key.push_str(value);
                    }
                    key.push('\0');
                    key.push_str(name);
                    Bind::History(key)
                }
            };
            bound.inputs.insert(name.clone(), bind);
        }
        let previous = self.instances.insert(instance.name.clone(), bound);
        if let Err(reason) = self.regroup() {
            match previous {
                Some(before) => self.instances.insert(instance.name.clone(), before),
                None => self.instances.remove(&instance.name),
            };
            self.regroup().ok();
            return Err(fail(reason));
        }
        self.reindex(&instance);
        Ok(())
    }

    /// Find every group's members again: its listed members and every other instance whose
    /// attributes hold all of its `members_where`.
    ///
    /// # Errors
    /// A group would have more than `max_members` members; nothing is changed.
    fn regroup(&mut self) -> Result<(), String> {
        let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (name, group) in &self.instances {
            let mut members = group.listed.clone();
            if !group.members_where.is_empty() {
                members.extend(
                    self.instances
                        .iter()
                        .filter(|(other, b)| {
                            *other != name
                                && group
                                    .members_where
                                    .iter()
                                    .all(|(k, v)| b.attributes.get(k) == Some(v))
                        })
                        .map(|(other, _)| other.clone()),
                );
            }
            members.sort();
            members.dedup();
            if members.len() > self.settings.max_members {
                return Err(format!(
                    "{name} would have more than {} members",
                    self.settings.max_members
                ));
            }
            found.insert(name.clone(), members);
        }
        for (name, members) in found {
            if let Some(b) = self.instances.get_mut(&name) {
                b.members = members;
            }
        }
        Ok(())
    }

    fn reindex(&mut self, changed: &Instance) {
        for (name, source) in &changed.inputs {
            let Some(Bind::History(key)) = self
                .instances
                .get(&changed.name)
                .and_then(|b| b.inputs.get(name))
                .cloned()
            else {
                continue;
            };
            if let Some(input) = self.catalogue.input(name) {
                self.holds.insert(key.clone(), input.hold_ms);
            }
            let users = self.listeners.entry(key.clone()).or_default();
            if !users.iter().any(|(i, n)| i == &changed.name && n == name) {
                users.push((changed.name.clone(), name.clone()));
            }
            match source {
                Source::Channel(id) => {
                    let keys = self.channels.entry(*id).or_default();
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
                Source::Business {
                    scope,
                    entity_kind,
                    field,
                    filter,
                } => {
                    if !self.business.iter().any(|b| b.key == key) {
                        self.business.push(BusinessListener {
                            scope: scope.clone(),
                            entity_kind: entity_kind.clone(),
                            field: field.clone(),
                            filter: filter.clone(),
                            key,
                        });
                    }
                }
                Source::Fixed(_) => {}
            }
        }
        self.parents = BTreeMap::new();
        for (name, bound) in &self.instances {
            for member in &bound.members {
                self.parents
                    .entry(member.clone())
                    .or_default()
                    .insert(name.clone());
            }
        }
    }

    /// Results to seal, oldest first; the queue is empty afterwards.
    pub fn take(&mut self) -> Vec<FormulaRecord> {
        self.results.drain(..).collect()
    }

    /// The last record taken in.
    pub fn checkpoint(&self) -> Option<u64> {
        self.position
    }

    /// What it holds at most.
    pub fn budget(&self) -> Budget {
        Budget {
            max_instances: self.settings.max_instances,
            max_bindings: self.settings.max_bindings,
            samples_per_input: self.settings.samples_per_input,
            max_pending: self.settings.max_pending,
            evaluation_cost: self.settings.evaluation_cost,
            windows_kept: self.settings.windows_kept,
        }
    }

    /// Counters of what was not used.
    pub fn health(&self) -> Health {
        self.health
    }

    /// Event time as far as the log has told.
    pub fn now(&self) -> Option<i64> {
        self.watermark
    }

    /// The Look of one formula for one instance: its latest sealed figure and the open
    /// window's running figure.
    pub fn look(&self, formula: &str, instance: &str) -> Option<Look> {
        let i = self.catalogue.position(formula)?;
        let f = &self.catalogue.formulas()[i];
        let bound = self.instances.get(instance)?;
        let sealed = self
            .sealed
            .range((i, instance.to_owned(), i64::MIN)..=(i, instance.to_owned(), i64::MAX))
            .next_back()
            .map(|(_, s)| s.result.clone());
        let open = self.watermark.and_then(|now| {
            let from = f.window_start(now);
            if now <= from {
                return None;
            }
            let mut provisional = BTreeMap::new();
            self.provisional(i, instance, from, now, &mut provisional);
            let _ = bound;
            provisional
                .remove(&(i, instance.to_owned()))
                .map(|outcome| (from, now, outcome))
        });
        Some(Look {
            title: f.title.clone(),
            sealed,
            open,
        })
    }

    /// Why `formula` for `instance` is what it is in the window holding `at`: each input it
    /// reads (readings in the window and the last value, or why there is none) and each formula
    /// it reads (its figure, per member for a roll-up). `None` for an unknown formula or
    /// instance.
    pub fn explain(&self, formula: &str, instance: &str, at: i64) -> Option<Explained> {
        let i = self.catalogue.position(formula)?;
        let f = self.catalogue.formulas()[i].clone();
        let bound = self.instances.get(instance)?;
        let from = f.window_start(at);
        let to = from.saturating_add(f.window_ms);
        let sealed = self.sealed.get(&(i, instance.to_owned(), from));
        let outcome = sealed.map_or_else(
            || self.outcome(&f, instance, bound, from, to, None).0,
            |s| s.outcome.clone(),
        );
        let mut because = Vec::new();
        for input in &f.reads {
            let what = match bound.inputs.get(input) {
                None => format!("not bound for {instance}"),
                Some(Bind::Fixed(v)) => format!("fixed at {v}"),
                Some(Bind::History(key)) => self.histories.get(key).map_or_else(
                    || "no reading".to_owned(),
                    |history| {
                        let inside = history
                            .readings()
                            .iter()
                            .filter(|r| r.at >= from && r.at < to)
                            .collect::<Vec<_>>();
                        let gapped = history
                            .gaps()
                            .iter()
                            .any(|g| g.start < to && g.end.is_none_or(|end| end > from));
                        match inside.last() {
                            _ if gapped => "a sealed gap in the window".to_owned(),
                            None => "no reading in the window".to_owned(),
                            Some(last) => format!(
                                "{} readings, the last {}",
                                inside.len(),
                                shown(&last.value.value)
                            ),
                        }
                    },
                ),
            };
            because.push(Because {
                name: input.clone(),
                of: instance.to_owned(),
                what,
            });
        }
        let whose = if f.over_members {
            bound.members.clone()
        } else {
            vec![instance.to_owned()]
        };
        for used in &f.uses {
            let Some(j) = self.catalogue.position(used) else {
                continue;
            };
            for who in &whose {
                let what = match self.sealed.get(&(j, who.clone(), from)) {
                    Some(s) => shown_outcome(&s.outcome),
                    None => "no figure sealed for the window".to_owned(),
                };
                because.push(Because {
                    name: used.clone(),
                    of: who.clone(),
                    what,
                });
            }
        }
        let not_shown = because.len().saturating_sub(self.settings.explain_items);
        because.truncate(self.settings.explain_items);
        Some(Explained {
            from_ms: from,
            to_ms: to,
            outcome,
            sealed: sealed.is_some(),
            because,
            not_shown,
        })
    }

    /// Compute `formula` for `instance` again over the window holding `at` from what is kept,
    /// sealing nothing (the design screen's replay). A window older than the windows kept is a
    /// gap that says so; `None` for an unknown formula or instance.
    pub fn replay(&self, formula: &str, instance: &str, at: i64) -> Option<Outcome> {
        let i = self.catalogue.position(formula)?;
        let f = &self.catalogue.formulas()[i];
        let bound = self.instances.get(instance)?;
        let from = f.window_start(at);
        if let Some(next) = self.next_close[i] {
            let kept = i64::from(self.settings.windows_kept).saturating_mul(f.window_ms);
            if from < next.saturating_sub(kept) {
                return Some(self.gap("older than the windows kept: its readings are gone".into()));
            }
        }
        let to = from.saturating_add(f.window_ms);
        Some(self.outcome(f, instance, bound, from, to, None).0)
    }

    /// What a schema's computed field shows for one place: the latest sealed figure of
    /// `formula` for the instance named `place` (the place's path up to the field's level), or a
    /// gap that says why there is none. Never a made-up number, never a running figure.
    pub fn computed(&self, formula: &str, place: &str) -> Outcome {
        if self.catalogue.formula(formula).is_none() {
            return self.gap(format!("no formula pack defines {formula}"));
        }
        let Some(look) = self.look(formula, place) else {
            return self.gap(format!("{place} is not bound to any formula"));
        };
        match look.sealed {
            Some(result) => result.outcome,
            None => self.gap(format!("no {formula} has been sealed for {place} yet")),
        }
    }

    fn provisional(
        &self,
        i: usize,
        instance: &str,
        from: i64,
        to: i64,
        done: &mut BTreeMap<(usize, String), Outcome>,
    ) {
        if done.contains_key(&(i, instance.to_owned())) {
            return;
        }
        let f = &self.catalogue.formulas()[i];
        let Some(bound) = self.instances.get(instance) else {
            return;
        };
        for used in &f.uses {
            let Some(j) = self.catalogue.position(used) else {
                continue;
            };
            self.provisional(j, instance, from, to, done);
            if f.over_members {
                for member in &bound.members {
                    self.provisional(j, member, from, to, done);
                }
            }
        }
        if !self.applies(f, instance, bound, from, Some(done)) {
            return;
        }
        let outcome = self.outcome(f, instance, bound, from, to, Some(done)).0;
        done.insert((i, instance.to_owned()), outcome);
    }

    fn applies(
        &self,
        f: &Formula,
        instance: &str,
        bound: &Bound,
        from: i64,
        provisional: Option<&BTreeMap<(usize, String), Outcome>>,
    ) -> bool {
        if f.over_members {
            return !bound.members.is_empty();
        }
        if f.reads.iter().any(|r| bound.inputs.contains_key(r)) {
            return true;
        }
        f.uses.iter().any(|u| {
            self.catalogue.position(u).is_some_and(|j| {
                self.sealed.contains_key(&(j, instance.to_owned(), from))
                    || provisional.is_some_and(|p| p.contains_key(&(j, instance.to_owned())))
            })
        })
    }

    /// Mark one formula's window for `instance`; false when the window is older than kept.
    fn mark(&mut self, i: usize, at: i64, instance: &str) -> bool {
        let f = &self.catalogue.formulas()[i];
        let ws = f.window_start(at);
        let next = *self.next_close[i].get_or_insert(ws);
        let kept = i64::from(self.settings.windows_kept).saturating_mul(f.window_ms);
        if ws < next.saturating_sub(kept) {
            return false;
        }
        self.marks.insert((i, ws, instance.to_owned()));
        true
    }

    /// A reading of `key` at `at`: mark what reads it; a reading too late for every formula
    /// that reads it is counted once.
    fn touched(&mut self, key: &str, at: i64) {
        let Some(users) = self.listeners.get(key).cloned() else {
            return;
        };
        let mut late = false;
        for (instance, input) in users {
            for i in self.readers.get(&input).cloned().unwrap_or_default() {
                late |= !self.mark(i, at, &instance);
            }
        }
        if late {
            self.health.too_late += 1;
        }
    }

    fn advance(&mut self, at: i64) {
        self.watermark = Some(self.watermark.map_or(at, |w| w.max(at)));
    }

    fn admit_raw(&mut self, envelope: &Envelope, raw: &kyubi_core::RawReading) {
        let Some(keys) = self.channels.get(&raw.channel.id()).cloned() else {
            return;
        };
        let projected = project(raw);
        for key in keys {
            let value = self.typed(&key, projected.clone());
            let history = self.histories.entry(&key);
            match history.push(
                &self.log,
                envelope,
                value,
                self.settings.source_skew_ms,
                self.merged,
                self.settings.samples_per_input,
            ) {
                Ok(()) => {
                    let at = history.readings().last().map(|r| r.at);
                    if let Some(at) = at {
                        self.advance(raw.t_wall.get().max(at));
                        self.touched(&key, at);
                    }
                }
                Err(kyubi_rules_engine::history::Error::Capacity(_)) => {
                    let at = raw.t_origin.unwrap_or(raw.t_wall).get();
                    self.overflowed(&key, at);
                }
                Err(_) => self.health.refused_backfill += 1,
            }
        }
    }

    fn overflowed(&mut self, key: &str, at: i64) {
        self.health.overflowed += 1;
        let range = self.overflow.entry(key.to_owned()).or_insert((at, at));
        range.0 = range.0.min(at);
        range.1 = range.1.max(at);
        self.touched(key, at);
    }

    fn admit_gap(&mut self, envelope: &Envelope, gap: &kyubi_core::DataGap) {
        let Some(keys) = self.channels.get(&gap.channel).cloned() else {
            return;
        };
        for key in keys {
            let history = self.histories.entry(&key);
            match history.push(
                &self.log,
                envelope,
                Value::Unknown,
                self.settings.source_skew_ms,
                self.merged,
                self.settings.samples_per_input,
            ) {
                Ok(()) => {
                    let start = history.gaps().last().map(|g| g.start);
                    self.advance(gap.detected_at.get());
                    if let Some(start) = start {
                        self.touched(&key, start);
                    }
                    self.touched(&key, gap.detected_at.get());
                }
                Err(_) => self.overflowed(&key, gap.detected_at.get()),
            }
        }
    }

    fn admit_business(
        &mut self,
        envelope: &Envelope,
        record: &kyubi_business::business::BusinessObservation,
    ) {
        if record.operation != kyubi_adapter_contract::submission::Operation::Upsert {
            return;
        }
        let kind = record.identity.entity_kind.as_str();
        let scope = record.identity.scope.as_str();
        let listeners = self
            .business
            .iter()
            .filter(|b| b.entity_kind == kind && b.scope.as_deref().is_none_or(|s| s == scope))
            .cloned()
            .collect::<Vec<_>>();
        if listeners.is_empty() {
            return;
        }
        let Ok(payload) = serde_json::from_slice::<serde_json::Value>(&record.payload) else {
            self.health.unreadable += 1;
            return;
        };
        let wall = record.received_at.get();
        let (at, time_source) = match record.source_updated_at_ms {
            Some(t) if t.abs_diff(wall) <= self.settings.source_skew_ms.unsigned_abs() => {
                (t, TimeSource::Origin)
            }
            _ => (wall, TimeSource::Wall),
        };
        for listener in listeners {
            if !listener.filter.iter().all(|(pointer, value)| {
                payload
                    .pointer(pointer)
                    .is_some_and(|v| as_text(v) == *value)
            }) {
                continue;
            }
            let raw = match payload.pointer(&listener.field) {
                Some(serde_json::Value::Bool(b)) => Value::Bool(*b),
                Some(serde_json::Value::Number(n)) => n
                    .as_i64()
                    .map(|v| Value::Integer(v, String::new()))
                    .or_else(|| {
                        n.as_f64()
                            .and_then(|v| Finite::new(v).ok())
                            .map(|v| Value::Quantity(v, String::new()))
                    })
                    .unwrap_or(Value::Unknown),
                Some(serde_json::Value::String(s)) => Value::Text(s.clone()),
                _ => Value::Unknown,
            };
            let value = self.typed(&listener.key, raw);
            let capacity = self.settings.samples_per_input;
            let history = self.histories.entry(&listener.key);
            if history.readings().len() + history.gaps().len() >= capacity {
                self.overflowed(&listener.key, at);
                continue;
            }
            history.admit(Reading {
                reference: RecordRef {
                    log: self.log.clone(),
                    seq: envelope.id(),
                },
                hash: *envelope.hash(),
                at,
                wall,
                time_source,
                order: self.merged,
                value: Evaluated::good(value),
                backfill: false,
            });
            self.advance(wall.max(at));
            self.touched(&listener.key, at);
        }
    }

    /// A projected value in its input's unit: numbers take the unit, flags count 1 or 0 for a
    /// number input; states keep the raw value.
    fn typed(&self, key: &str, value: Value) -> Value {
        let Some(input) = key
            .rsplit('\0')
            .next()
            .and_then(|n| self.catalogue.input(n))
        else {
            return value;
        };
        match (&input.kind, value) {
            (InputKind::Number(unit), Value::Integer(v, _)) => Value::Integer(v, unit.clone()),
            (InputKind::Number(unit), Value::Quantity(v, _)) => Value::Quantity(v, unit.clone()),
            (InputKind::Number(unit), Value::Bool(b)) => Value::Integer(i64::from(b), unit.clone()),
            (InputKind::Number(_), _) => Value::Unknown,
            (InputKind::State(_), v) => v,
        }
    }

    /// Close every window event time has passed, recompute reopened ones, in dependency order.
    fn settle(&mut self) {
        let Some(now) = self.watermark else {
            return;
        };
        let mut closed_any = false;
        for i in 0..self.catalogue.formulas().len() {
            let Some(mut w) = self.next_close[i] else {
                continue;
            };
            let (len, settle) = {
                let f = &self.catalogue.formulas()[i];
                (f.window_ms, self.settings.settle_ms)
            };
            // Closed windows reopened by late data (or waiting for room): recompute.
            let reopened = self
                .marks
                .range((i, i64::MIN, String::new())..(i, w, String::new()))
                .cloned()
                .collect::<Vec<_>>();
            for mark in reopened {
                self.marks.remove(&mark);
                self.compute(i, &mark.2, mark.1);
            }
            while w
                .checked_add(len)
                .and_then(|e| e.checked_add(settle))
                .is_some_and(|e| e <= now)
            {
                let mut todo: BTreeSet<String> = self
                    .marks
                    .range((i, w, String::new())..(i, w.saturating_add(1), String::new()))
                    .map(|m| m.2.clone())
                    .collect();
                for instance in &todo {
                    self.marks.remove(&(i, w, instance.clone()));
                }
                let previous = w.saturating_sub(len);
                todo.extend(
                    self.sealed
                        .iter()
                        .filter(|((j, _, ws), s)| {
                            *j == i && *ws == previous && matches!(s.outcome, Outcome::Value { .. })
                        })
                        .map(|((_, inst, _), _)| inst.clone()),
                );
                if todo.is_empty() {
                    let later = self
                        .marks
                        .range((i, w, String::new())..(i + 1, i64::MIN, String::new()))
                        .next()
                        .map(|m| m.1);
                    let last = self.catalogue.formulas()[i]
                        .window_start(now.saturating_sub(settle).saturating_sub(len));
                    w = later.map_or(last.saturating_add(len), |l| {
                        l.min(last.saturating_add(len))
                    });
                    if later.is_none() {
                        break;
                    }
                    continue;
                }
                for instance in todo {
                    self.compute(i, &instance, w);
                }
                closed_any = true;
                w = w.saturating_add(len);
            }
            self.next_close[i] = Some(w);
        }
        if closed_any {
            self.prune();
        }
    }

    fn compute(&mut self, i: usize, instance: &str, from: i64) {
        let f = self.catalogue.formulas()[i].clone();
        let Some(bound) = self.instances.get(instance).cloned() else {
            return;
        };
        if !self.applies(&f, instance, &bound, from, None) {
            return;
        }
        let to = from.saturating_add(f.window_ms);
        let (outcome, readings, last_seq) = self.outcome(&f, instance, &bound, from, to, None);
        let key = (i, instance.to_owned(), from);
        let revision = match self.sealed.get(&key) {
            Some(s) if s.outcome == outcome => return,
            Some(s) => s.revision.saturating_add(1),
            None => 0,
        };
        if self.results.len() >= self.settings.max_pending {
            self.health.deferred += 1;
            self.marks.insert((i, from, instance.to_owned()));
            return;
        }
        let result = FormulaResult {
            formula: f.id.clone(),
            digest: f.digest,
            instance: instance.to_owned(),
            from_ms: from,
            to_ms: to,
            revision,
            outcome: outcome.clone(),
            readings,
            last_seq,
        };
        self.sealed.insert(
            key,
            Sealed {
                outcome,
                revision,
                result: result.clone(),
            },
        );
        self.results.push_back(FormulaRecord::Result(result));
        // What reads this formula: the same instance, and the instances it is a member of.
        let mut targets = vec![instance.to_owned()];
        targets.extend(self.parents.get(instance).into_iter().flatten().cloned());
        for (j, g) in self.catalogue.formulas().iter().enumerate().skip(i + 1) {
            if g.uses.contains(&f.id) {
                for target in &targets {
                    self.marks.insert((j, from, target.clone()));
                }
                self.next_close[j].get_or_insert(from);
            }
        }
    }

    fn outcome(
        &self,
        f: &Formula,
        instance: &str,
        bound: &Bound,
        from: i64,
        to: i64,
        provisional: Option<&BTreeMap<(usize, String), Outcome>>,
    ) -> (Outcome, u64, u64) {
        let mut readings = 0u64;
        let mut last_seq = 0u64;
        for input in &f.reads {
            if let Some(Bind::History(key)) = bound.inputs.get(input)
                && let Some(history) = self.histories.get(key)
            {
                for r in history
                    .readings()
                    .iter()
                    .filter(|r| r.at >= from && r.at < to)
                {
                    readings += 1;
                    last_seq = last_seq.max(r.reference.seq.get());
                }
            }
        }
        for input in &f.reads {
            if let Some(Bind::History(key)) = bound.inputs.get(input)
                && self
                    .overflow
                    .get(key)
                    .is_some_and(|(a, b)| *a < to && *b >= from)
            {
                return (
                    self.gap(format!(
                        "more readings of {input} in the window than kept (samples_per_input)"
                    )),
                    readings,
                    last_seq,
                );
            }
        }
        let view = Window {
            engine: self,
            instance,
            bound,
            from,
            to,
            provisional,
        };
        let mut cost = self.settings.evaluation_cost;
        let units = self.catalogue.units();
        let outcome = match evaluate::evaluate(&f.tree, &view, units, to, &mut cost) {
            Err(evaluate::Error::Cost) => self.gap("evaluation work budget exceeded".into()),
            Err(e) => self.gap(e.to_string()),
            Ok(evaluated) => match number(&evaluated.value) {
                Some((v, unit)) => {
                    let unit = if unit.is_empty() { "1" } else { unit };
                    match units.convert(v, unit, &f.unit) {
                        Ok(v) => Outcome::Value {
                            value: v.get(),
                            unit: f.unit.clone(),
                            uncertain: evaluated.quality == Quality::Uncertain,
                        },
                        Err(_) => self.gap(format!("{unit} does not convert to {}", f.unit)),
                    }
                }
                None => self.gap(self.reason(f, &view)),
            },
        };
        (outcome, readings, last_seq)
    }

    fn gap(&self, reason: String) -> Outcome {
        Outcome::Gap(reason.chars().take(self.settings.reason_chars).collect())
    }

    /// Why a formula has no figure for a window, in plain words.
    fn reason(&self, f: &Formula, view: &Window<'_>) -> String {
        for input in &f.reads {
            match view.bound.inputs.get(input) {
                None => return format!("{input} is not bound for {}", view.instance),
                Some(Bind::Fixed(_)) => {}
                Some(Bind::History(key)) => {
                    let Some(history) = self.histories.get(key) else {
                        return format!("no reading of {input}");
                    };
                    if let Some(why) = self.input_reason(input, key, history, view) {
                        return why;
                    }
                }
            }
        }
        if f.over_members && view.bound.members.is_empty() {
            return format!("{} has no members", view.instance);
        }
        for used in &f.uses {
            let Some(j) = self.catalogue.position(used) else {
                continue;
            };
            let mut whose = vec![view.instance.to_owned()];
            if f.over_members {
                whose.extend(view.bound.members.iter().cloned());
            }
            for who in &whose {
                match view.formula(j, who) {
                    Some(Outcome::Gap(why)) => return format!("{used} of {who}: {why}"),
                    None if !f.over_members || who != view.instance => {
                        return format!("{used} of {who} has no result for the window");
                    }
                    _ => {}
                }
            }
        }
        let mut cost = self.settings.evaluation_cost;
        if let Some(divisor) = zero_divisor(&f.tree, view, self.catalogue.units(), &mut cost) {
            return format!("division by zero: {divisor} is 0");
        }
        "not computable from its inputs".into()
    }

    fn input_reason(
        &self,
        input: &str,
        key: &str,
        history: &History,
        view: &Window<'_>,
    ) -> Option<String> {
        if history
            .gaps()
            .iter()
            .any(|g| g.start < view.to && g.end.is_none_or(|end| end > view.from))
        {
            return Some(format!("{input} has a sealed gap in the window"));
        }
        let inside = history
            .readings()
            .iter()
            .filter(|r| r.at >= view.from && r.at < view.to);
        if let Some(r) = inside.clone().find(|r| r.value.value == Value::Unknown) {
            return Some(format!(
                "{input} has a reading that is bad or not a number (record {})",
                r.reference.seq.get()
            ));
        }
        if let Some(InputKind::State(states)) = self.catalogue.input(input).map(|i| &i.kind)
            && let Some(r) = inside
                .clone()
                .find(|r| !states.contains_key(&raw_text(&r.value.value)))
        {
            return Some(format!(
                "{input} reads {}, which is not one of its states (record {})",
                raw_text(&r.value.value),
                r.reference.seq.get()
            ));
        }
        let hold = self
            .holds
            .get(key)
            .copied()
            .unwrap_or(self.settings.hold_ms);
        if inside.clone().next().is_none() && !history.value(view.from, hold, true).complete() {
            return Some(format!("no reading of {input} in or held into the window"));
        }
        None
    }

    fn prune(&mut self) {
        let mut horizon = i64::MAX;
        for (i, f) in self.catalogue.formulas().iter().enumerate() {
            if let Some(next) = self.next_close[i] {
                let kept = i64::from(self.settings.windows_kept)
                    .saturating_add(1)
                    .saturating_mul(f.window_ms);
                horizon = horizon.min(next.saturating_sub(kept));
                let oldest = next.saturating_sub(kept);
                self.sealed.retain(|(j, _, ws), _| *j != i || *ws >= oldest);
            }
        }
        if horizon == i64::MAX {
            return;
        }
        let longest_hold = self.holds.values().copied().max().unwrap_or(0);
        let cutoff = horizon.saturating_sub(longest_hold);
        for history in self.histories.values_mut() {
            history.retain_since(cutoff);
        }
        self.overflow.retain(|_, (_, last)| *last >= cutoff);
    }
}

impl kyubi_profiler::read::Feed for Formulas {
    fn feed(&mut self, envelope: &Envelope) {
        self.position = Some(envelope.id().get());
        self.merged = self.merged.saturating_add(1);
        match envelope.record() {
            Record::RawPayload(raw) => self.admit_raw(envelope, raw),
            Record::DataGap(gap) => self.admit_gap(envelope, gap),
            _ => {
                if let Some(Ok(record)) =
                    envelope.open::<kyubi_business::business::BusinessObservation>()
                {
                    self.admit_business(envelope, &record);
                }
            }
        }
        self.settle();
    }
}

/// A record field as text for a filter: a string as it is, a number or a flag as written.
fn as_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn number(value: &Value) -> Option<(f64, &str)> {
    match value {
        Value::Integer(v, u) => Some((*v as f64, u)),
        Value::Quantity(v, u) => Some((v.get(), u)),
        _ => None,
    }
}

/// A raw value as a state list writes it: `1`, `2.5`, `true`, `RUN`.
/// A kept value in plain words, with its unit.
fn shown(value: &Value) -> String {
    match number(value) {
        Some((v, unit)) if !unit.is_empty() => format!("{v} {unit}"),
        _ => raw_text(value),
    }
}

/// A figure in plain words.
fn shown_outcome(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Value { value, unit, .. } => format!("{value} {unit}"),
        Outcome::Gap(why) => format!("gap: {why}"),
    }
}

fn raw_text(value: &Value) -> String {
    match value {
        Value::Integer(v, _) => v.to_string(),
        Value::Quantity(v, _) => {
            let v = v.get();
            if v.fract() == 0.0 && v.abs() < 9.0e15 {
                format!("{}", v as i64)
            } else {
                v.to_string()
            }
        }
        Value::Bool(b) => b.to_string(),
        Value::Text(t) | Value::Thing(t) => t.clone(),
        Value::Unknown => String::new(),
    }
}

/// The first divisor in the expression that evaluates to zero, as written.
fn zero_divisor(
    tree: &Expression,
    view: &dyn View,
    units: &kyubi_rules_lang::pack::Pack,
    cost: &mut usize,
) -> Option<String> {
    match tree {
        Expression::Atom(_) => None,
        Expression::Unary(_, a) => zero_divisor(a, view, units, cost),
        Expression::Binary(op, a, b) => zero_divisor(a, view, units, cost)
            .or_else(|| zero_divisor(b, view, units, cost))
            .or_else(|| {
                if op != "/" {
                    return None;
                }
                let at = view.window(WINDOW, 0).map_or(0, |(_, to)| to);
                let value = evaluate::evaluate(b, view, units, at, cost).ok()?;
                number(&value.value)
                    .is_some_and(|(v, _)| v == 0.0)
                    .then(|| written(b))
            }),
        Expression::Call(_, args) => args
            .iter()
            .find_map(|(_, e)| zero_divisor(e, view, units, cost)),
    }
}

/// An expression as written (spacing normalised).
fn written(tree: &Expression) -> String {
    match tree {
        Expression::Atom(a) => a.clone(),
        Expression::Unary(op, a) => format!("{op}{}", written(a)),
        Expression::Binary(op, a, b) => format!("({} {op} {})", written(a), written(b)),
        Expression::Call(name, args) => format!(
            "{name}({})",
            args.iter()
                .map(|(n, e)| match n {
                    Some(n) => format!("{n}: {}", written(e)),
                    None => written(e),
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// One instance and one window, as the evaluator asks it.
struct Window<'a> {
    engine: &'a Formulas,
    instance: &'a str,
    bound: &'a Bound,
    from: i64,
    to: i64,
    provisional: Option<&'a BTreeMap<(usize, String), Outcome>>,
}

impl Window<'_> {
    fn formula(&self, j: usize, instance: &str) -> Option<Outcome> {
        if let Some(p) = self.provisional {
            return p.get(&(j, instance.to_owned())).cloned();
        }
        self.engine
            .sealed
            .get(&(j, instance.to_owned(), self.from))
            .map(|s| s.outcome.clone())
    }

    fn history(&self, name: &str) -> Option<(&History, i64)> {
        let Some(Bind::History(key)) = self.bound.inputs.get(name) else {
            return None;
        };
        let hold = self
            .engine
            .holds
            .get(key)
            .copied()
            .unwrap_or(self.engine.settings.hold_ms);
        self.engine.histories.get(key).map(|h| (h, hold))
    }
}

impl View for Window<'_> {
    fn member_name(&self) -> Option<&str> {
        Some(self.instance)
    }
    fn members(
        &self,
        _at: i64,
        cost: &mut usize,
    ) -> Result<Vec<Box<dyn View + '_>>, evaluate::Error> {
        let mut members: Vec<Box<dyn View + '_>> = Vec::new();
        for member in &self.bound.members {
            *cost = cost.checked_sub(1).ok_or(evaluate::Error::Cost)?;
            if let Some((name, bound)) = self.engine.instances.get_key_value(member) {
                members.push(Box::new(Window {
                    engine: self.engine,
                    instance: name,
                    bound,
                    from: self.from,
                    to: self.to,
                    provisional: self.provisional,
                }));
            }
        }
        Ok(members)
    }
    fn value(&self, name: &str, at: i64) -> Evaluated {
        if name == WINDOW_LENGTH {
            return Finite::new((self.to - self.from) as f64 / 1000.0)
                .map(|v| Evaluated::good(Value::Quantity(v, "s".into())))
                .unwrap_or_else(|_| Evaluated::unknown());
        }
        if let Some(j) = self.engine.catalogue.position(name) {
            return match self.formula(j, self.instance) {
                Some(Outcome::Value {
                    value,
                    unit,
                    uncertain,
                }) => Finite::new(value)
                    .map(|v| Evaluated {
                        value: Value::Quantity(v, unit),
                        quality: if uncertain {
                            Quality::Uncertain
                        } else {
                            Quality::Good
                        },
                    })
                    .unwrap_or_else(|_| Evaluated::unknown()),
                _ => Evaluated::unknown(),
            };
        }
        match self.bound.inputs.get(name) {
            Some(Bind::Fixed(v)) => {
                let unit = match self.engine.catalogue.input(name).map(|i| &i.kind) {
                    Some(InputKind::Number(unit)) => unit.clone(),
                    _ => String::new(),
                };
                Finite::new(*v)
                    .map(|v| Evaluated::good(Value::Quantity(v, unit)))
                    .unwrap_or_else(|_| Evaluated::unknown())
            }
            Some(Bind::History(_)) => self
                .history(name)
                .map(|(h, hold)| h.value(at, hold, true))
                .unwrap_or_else(Evaluated::unknown),
            None => Evaluated::unknown(),
        }
    }
    fn samples(&self, name: &str, start: i64, end: i64) -> Vec<Sample> {
        // A window holds its start, not its end: the next window starts there.
        let last = if end == self.to {
            end.saturating_sub(1)
        } else {
            end
        };
        self.history(name)
            .map(|(h, _)| h.samples(start, last, true))
            .unwrap_or_default()
    }
    fn boundaries(&self, start: i64, end: i64) -> Vec<i64> {
        let mut times = Vec::new();
        for name in self.bound.inputs.keys() {
            if let Some((h, hold)) = self.history(name) {
                times.extend(h.boundaries(start, end, hold));
            }
        }
        times
    }
    fn window(&self, name: &str, _at: i64) -> Option<(i64, i64)> {
        (name == WINDOW).then_some((self.from, self.to))
    }
    fn counter(&self, name: &str) -> Option<(Value, Value)> {
        let input = self.engine.catalogue.input(name)?;
        let (InputKind::Number(unit), Some(c)) = (&input.kind, input.counter) else {
            return None;
        };
        Some((
            Value::Quantity(Finite::new(c.maximum).ok()?, unit.clone()),
            Value::Quantity(Finite::new(c.reset).ok()?, unit.clone()),
        ))
    }
    fn state(&self, name: &str, value: &Value) -> Option<String> {
        match &self.engine.catalogue.input(name)?.kind {
            InputKind::State(states) => states.get(&raw_text(value)).cloned(),
            InputKind::Number(_) => None,
        }
    }
}
