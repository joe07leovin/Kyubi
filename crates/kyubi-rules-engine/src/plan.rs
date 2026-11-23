//! Checked executable plans; all resource bounds are supplied by the host's settings.
use kyubi_core::Hash32;
use kyubi_expr::evaluate::{self, Type};
use kyubi_rules_contract::rules::{MAX_FRAME_BYTES, RuleId, Value, binding_hash, definition_hash};
use kyubi_rules_lang::{
    document::{Document, Kind, Limits},
    expression::{self, Expression},
    pack::Pack,
};
use std::collections::{BTreeMap, BTreeSet};

/// Admission and runtime bounds. No bound is inferred from machine memory.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Maximum proposal bytes.
    pub document_bytes: usize,
    /// Maximum syntax nesting and chained dependency depth.
    pub expression_depth: usize,
    /// Maximum work per instance evaluation, including temporal visits.
    pub expression_cost: usize,
    /// Maximum retained samples for a rule (derived from declared rate and horizons at check).
    pub samples_per_rule: usize,
    /// Maximum instances admitted for one rule.
    pub instances_per_rule: usize,
    /// Maximum concurrently provisional windows per instance.
    pub windows_per_instance: usize,
    /// Resident state budget per rule in bytes.
    pub rule_state_budget: usize,
    /// Maximum encoded checkpoint payload, strictly below the shared frame bound.
    pub checkpoint_bytes: usize,
    /// Checkpoint cadence in event-time milliseconds.
    pub checkpoint_interval: i64,
    /// Sealed tick cadence in milliseconds, aligned to UTC epoch.
    pub tick_interval: i64,
    /// Maximum accepted source/wall skew in milliseconds.
    pub max_source_skew: i64,
    /// Incomplete duration before one unavailable health transition.
    pub unavailable_after: i64,
    /// Declared peak samples per input per second, used to refuse state oversubscription.
    pub input_rate: u64,
    /// Per-input peak rates keyed by `rule_id.input_name`; sealed settings use
    /// `input_rate.<rule_id>.<input_name>`. The scalar is the bootstrap fallback.
    #[serde(default)]
    pub input_rates: BTreeMap<String, u64>,
    /// Maximum estimated bytes per retained projected sample (including lineage).
    pub sample_bytes: usize,
    /// Maximum records retained in a rehearsal report; larger ranges must be paged by the host.
    pub report_records: usize,
    /// Maximum source envelopes materialized for one captured tick.
    pub input_records_per_tick: usize,
    /// Maximum derived envelopes produced by one tick before applying backpressure.
    pub output_records_per_tick: usize,
    /// Maximum rules in a site; bounds dependency graph and subscriptions.
    pub rules: usize,
    /// Maximum actions emitted per instance per event-time budget interval.
    pub actions_per_interval: usize,
    /// Action budget interval in milliseconds.
    pub action_interval: i64,
    /// Threads that evaluate independent rules of one tick together (1 = serial). Output
    /// is merged in rule order, so it is byte-identical for any count.
    #[serde(default = "one_worker")]
    pub evaluation_workers: usize,
}
fn one_worker() -> usize {
    1
}
/// Attributes every site model answers for a thing (`this.name`, `this.kind`, `this.id`),
/// typed for the checker. A pack's attribute units add more.
pub fn thing_names() -> BTreeMap<String, kyubi_expr::evaluate::Type> {
    ["this.name", "this.kind", "this.id"]
        .into_iter()
        .map(|name| (name.to_owned(), kyubi_expr::evaluate::Type::Text))
        .collect()
}
impl Policy {
    /// Refuse nonpositive time/capacity settings and oversized checkpoint frames.
    /// # Errors
    /// Returns the specific invalid policy name.
    pub fn validate(&self) -> Result<(), Error> {
        for (name, value) in [
            ("document_bytes", self.document_bytes),
            ("expression_depth", self.expression_depth),
            ("expression_cost", self.expression_cost),
            ("samples_per_rule", self.samples_per_rule),
            ("instances_per_rule", self.instances_per_rule),
            ("windows_per_instance", self.windows_per_instance),
            ("rule_state_budget", self.rule_state_budget),
            ("checkpoint_bytes", self.checkpoint_bytes),
            ("sample_bytes", self.sample_bytes),
            ("rules", self.rules),
            ("report_records", self.report_records),
            ("input_records_per_tick", self.input_records_per_tick),
            ("output_records_per_tick", self.output_records_per_tick),
            ("actions_per_interval", self.actions_per_interval),
            ("evaluation_workers", self.evaluation_workers),
        ] {
            if value == 0 {
                return Err(Error::Policy(name));
            }
        }
        for (name, value) in [
            ("checkpoint_interval", self.checkpoint_interval),
            ("tick_interval", self.tick_interval),
            ("action_interval", self.action_interval),
        ] {
            if value <= 0 {
                return Err(Error::Policy(name));
            }
        }
        if self.max_source_skew < 0
            || self.unavailable_after < 0
            || self.input_rate == 0
            || self.input_rates.values().any(|r| *r == 0)
        {
            return Err(Error::Policy("time/rate"));
        }
        if self.checkpoint_bytes >= MAX_FRAME_BYTES {
            return Err(Error::Policy("checkpoint_bytes"));
        }
        Ok(())
    }
}
/// Plan refusal with source-preserving causes.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Strict document failure.
    #[error(transparent)]
    Document(#[from] kyubi_rules_lang::document::Error),
    /// Expression typing, units or admission failure.
    #[error(transparent)]
    Expression(#[from] evaluate::Error),
    /// Unit catalogue failure.
    #[error(transparent)]
    Unit(#[from] kyubi_rules_lang::pack::Error),
    /// Core identifier refusal.
    #[error(transparent)]
    Value(#[from] kyubi_core::ValueError),
    /// A rules value or record its owner refuses.
    #[error("{0}")]
    Rules(#[from] kyubi_rules_contract::rules::RulesError),
    /// Misconfigured host bound.
    #[error("invalid rules setting {0}")]
    Policy(&'static str),
    /// A missing or invalid semantic field.
    #[error("invalid rule field {0}")]
    Field(String),
    /// A rule cannot fit its declared state budget.
    #[error("rule state budget exceeded: needs {needed} bytes, limit {limit}")]
    State {
        /// Estimated worst-case retained state.
        needed: usize,
        /// Supplied byte limit.
        limit: usize,
    },
    /// A cycle or unresolved dependency cannot run.
    #[error("cyclic or missing rule dependency: {0}")]
    Cycle(String),
}
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Input {
    pub of: serde_json::Value,
    pub path: Vec<String>,
    pub measure: Option<String>,
    pub sort: String,
    pub unit: String,
    pub uncertain: bool,
    pub hold: i64,
    pub counter: Option<(Value, Value)>,
}
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Window {
    pub span: i64,
    pub interval: i64,
}
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Trigger {
    Change(Vec<String>, BTreeMap<String, Value>),
    Rise(Expression),
    Fall(Expression),
    Every(i64),
    Hysteresis(Expression, Expression),
}
#[derive(Debug, Clone)]
pub(crate) struct Action {
    pub name: String,
    pub enter: bool,
    pub early: bool,
    pub operation: String,
    pub parameters: serde_json::Value,
    pub cooldown: i64,
    pub valid_for: i64,
}
/// A schema-, type- and budget-checked rule and binding. Construction grants no signing authority.
#[derive(Debug, Clone)]
pub struct Plan {
    pub(crate) expression_depth: usize,
    pub(crate) carry_over: bool,
    pub(crate) site: kyubi_rules_contract::rules::SiteId,
    pub(crate) names: BTreeMap<String, Type>,
    pub(crate) id: RuleId,
    pub(crate) version: u32,
    pub(crate) definition: Hash32,
    pub(crate) binding: Hash32,
    pub(crate) kind: String,
    pub(crate) across: bool,
    pub(crate) selector: Option<Expression>,
    pub(crate) inputs: BTreeMap<String, Input>,
    pub(crate) lets: Vec<(String, Expression)>,
    pub(crate) bindings: BTreeMap<String, Value>,
    pub(crate) windows: BTreeMap<String, Window>,
    pub(crate) triggers: Vec<Trigger>,
    pub(crate) late: i64,
    pub(crate) condition: Option<Expression>,
    pub(crate) value: Option<Expression>,
    pub(crate) result_kind: String,
    pub(crate) actions: Vec<Action>,
    pub(crate) horizon: i64,
    pub(crate) canonical: Vec<u8>,
    pub(crate) binding_canonical: Vec<u8>,
}
fn text<'a>(v: &'a serde_json::Value, key: &str) -> Result<&'a str, Error> {
    v[key].as_str().ok_or_else(|| Error::Field(key.into()))
}
fn expr(s: &str, p: &Policy) -> Result<Expression, Error> {
    expression::parse(s, p.document_bytes, p.expression_depth)
        .map_err(evaluate::Error::from)
        .map_err(Error::from)
}
fn millis(v: &serde_json::Value, key: &str, default: i64) -> Result<i64, Error> {
    v.get(key)
        .map(|_| evaluate::duration(text(v, key)?).map_err(Error::from))
        .unwrap_or(Ok(default))
}
fn literal(v: &serde_json::Value, p: &Pack) -> Result<Value, Error> {
    if let Some(s) = v.as_str() {
        if s.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+') {
            Ok(p.quantity(s)?)
        } else {
            Ok(Value::Text(s.into()))
        }
    } else if let Some(b) = v.as_bool() {
        Ok(Value::Bool(b))
    } else if let Some(s) = v["thing"].as_str() {
        Ok(Value::Thing(s.into()))
    } else {
        Err(Error::Field("binding literal".into()))
    }
}
fn nonnegative(value: Value, target: &str, pack: &Pack) -> Result<Value, Error> {
    match value {
        Value::Integer(n, unit) if n >= 0 && unit == target => Ok(Value::Integer(n, unit)),
        Value::Integer(n, unit) if n >= 0 => {
            let n = pack.convert(n as f64, &unit, target)?;
            if n.get() < 0.0 {
                return Err(Error::Field("negative bound after conversion".into()));
            }
            Ok(Value::Quantity(n, target.into()))
        }
        Value::Quantity(n, unit) if n.get() >= 0.0 => {
            let n = pack.convert(n.get(), &unit, target)?;
            if n.get() < 0.0 {
                return Err(Error::Field("negative bound after conversion".into()));
            }
            Ok(Value::Quantity(n, target.into()))
        }
        _ => Err(Error::Field("expected nonnegative quantity".into())),
    }
}
pub(crate) fn value_type(v: &Value) -> Type {
    match v {
        Value::Integer(_, u) | Value::Quantity(_, u) => Type::Number(u.clone()),
        Value::Bool(_) | Value::Unknown => Type::Bool,
        _ => Type::Text,
    }
}
impl Plan {
    /// Check source files against the catalogue and known model/settings expression types.
    /// Bindings resolve named things before this call; they contain stable ids at runtime.
    /// # Errors
    /// Refuses invalid language, cycles, unit mismatch, missing dependencies and state over budget.
    pub fn check(
        rule: &str,
        binding: &str,
        pack: &Pack,
        policy: &Policy,
        mut names: BTreeMap<String, Type>,
    ) -> Result<Self, Error> {
        let external_names = names.clone();
        policy.validate()?;
        pack.validate()?;
        let limits = Limits {
            bytes: policy.document_bytes,
            depth: policy.expression_depth,
        };
        let rule = Document::parse(Kind::Rule, rule, limits, pack)?;
        let binding = Document::parse(Kind::Binding, binding, limits, pack)?;
        let r = rule.value();
        let b = binding.value();
        if r["id"] != b["rule"] {
            return Err(Error::Field("binding.rule".into()));
        }
        let id = RuleId::new(text(r, "id")?)?;
        let version = r["version"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| Error::Field("version".into()))?;
        let mut bindings = BTreeMap::new();
        if let Some(values) = b["binding"].as_object() {
            for (name, v) in values {
                let value = literal(v, pack)?;
                names.insert(format!("binding.{name}"), value_type(&value));
                bindings.insert(name.clone(), value);
            }
        }
        let mut inputs = BTreeMap::new();
        if let Some(values) = r["inputs"].as_object() {
            for (name, v) in values {
                let unit = pack.resolve(text(v, "unit")?)?.0.to_owned();
                names.insert(name.clone(), Type::Number(unit.clone()));
                let counter = if let Some(c) = v.get("counter") {
                    let maximum = nonnegative(pack.quantity(text(c, "max")?)?, &unit, pack)?;
                    let threshold =
                        nonnegative(pack.quantity(text(c, "reset_threshold")?)?, &unit, pack)?;
                    let numeric = |v: &Value| match v {
                        Value::Integer(n, _) => *n as f64,
                        Value::Quantity(n, _) => n.get(),
                        _ => f64::NAN,
                    };
                    if numeric(&maximum) <= 0.0 || numeric(&threshold) > numeric(&maximum) {
                        return Err(Error::Field("counter bounds".into()));
                    }
                    Some((maximum, threshold))
                } else {
                    None
                };
                inputs.insert(
                    name.clone(),
                    Input {
                        of: v["of"].clone(),
                        path: v["path"]
                            .as_array()
                            .map(|p| {
                                p.iter()
                                    .filter_map(|v| v.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        measure: v["measure"].as_str().map(str::to_owned),
                        sort: v["sort"].as_str().unwrap_or("reading").into(),
                        unit,
                        uncertain: v["quality"] == "good_or_uncertain",
                        hold: millis(v, "hold_up_to", 0)?,
                        counter,
                    },
                );
            }
        }
        let mut windows = BTreeMap::new();
        let mut horizon = inputs.values().map(|i| i.hold).max().unwrap_or(0);
        let late = millis(r, "late_up_to", 0)?;
        if let Some(values) = r["windows"].as_object() {
            for (name, v) in values {
                let span = millis(v, "span", 0)?;
                let end = text(v, "ends_at")?;
                let interval = evaluate::duration(
                    end.strip_prefix("tick ")
                        .ok_or_else(|| Error::Field("window.ends_at".into()))?,
                )?;
                if interval <= 0 || span <= 0 {
                    return Err(Error::Field("window duration".into()));
                }
                let pending = usize::try_from(late / interval + 2).unwrap_or(usize::MAX);
                if pending > policy.windows_per_instance {
                    return Err(Error::Policy("windows_per_instance"));
                }
                horizon = horizon.max(span);
                names.insert(format!("window.{name}"), Type::Window);
                windows.insert(name.clone(), Window { span, interval });
            }
        }
        let mut cost = policy.expression_cost;
        let mut lets = Vec::new();
        let mut pending = BTreeMap::new();
        if let Some(values) = r["let"].as_object() {
            for (name, v) in values {
                pending.insert(
                    name.clone(),
                    expr(
                        v.as_str().ok_or_else(|| Error::Field(name.clone()))?,
                        policy,
                    )?,
                );
            }
        }
        while !pending.is_empty() {
            let mut progress = false;
            for (name, expression) in pending.clone() {
                let mut trial = cost;
                if let Ok(ty) = evaluate::check(&expression, &names, pack, &mut trial) {
                    names.insert(name.clone(), ty);
                    lets.push((name.clone(), expression));
                    pending.remove(&name);
                    cost = trial;
                    progress = true;
                }
            }
            if !progress {
                return Err(Error::Cycle(
                    pending.keys().cloned().collect::<Vec<_>>().join(","),
                ));
            }
        }
        let across = r["scope"].get("across").is_some();
        let scope = &r["scope"][if across { "across" } else { "for_each" }];
        let selector = scope["where"]
            .as_str()
            .map(|s| expr(s, policy))
            .transpose()?;
        if let Some(e) = &selector
            && evaluate::check(e, &names, pack, &mut cost)? != Type::Bool
        {
            return Err(Error::Field("scope.where".into()));
        }
        let mut triggers = Vec::new();
        if let Some(values) = r["when"].as_array() {
            for v in values {
                if let Some(list) = v["on_change"].as_array() {
                    let list = list
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect::<Vec<_>>();
                    if list.iter().any(|n| !inputs.contains_key(n)) {
                        return Err(Error::Field("on_change input".into()));
                    }
                    let mut bands = BTreeMap::new();
                    if let Some(values) = v["deadband"].as_object() {
                        for (n, b) in values {
                            if !list.contains(n) {
                                return Err(Error::Field("deadband input".into()));
                            }
                            bands.insert(
                                n.clone(),
                                nonnegative(literal(b, pack)?, &inputs[n].unit, pack)?,
                            );
                        }
                    }
                    triggers.push(Trigger::Change(list, bands));
                }
                if v.get("deadband").is_some() && v.get("on_change").is_none() {
                    return Err(Error::Field("deadband needs on_change".into()));
                }
                if v.get("every").is_some() {
                    let ms = millis(v, "every", 0)?;
                    if ms <= 0 {
                        return Err(Error::Field("every".into()));
                    }
                    triggers.push(Trigger::Every(ms));
                }
                for key in ["on_rise", "on_fall"] {
                    if let Some(s) = v[key].as_str() {
                        let expression = expr(s, policy)?;
                        if evaluate::check(&expression, &names, pack, &mut cost)? != Type::Bool {
                            return Err(Error::Field(key.into()));
                        }
                        triggers.push(if key == "on_rise" {
                            Trigger::Rise(expression)
                        } else {
                            Trigger::Fall(expression)
                        });
                    }
                }
                if let Some(v) = v.get("hysteresis") {
                    let on = expr(text(v, "on")?, policy)?;
                    let off = expr(text(v, "off")?, policy)?;
                    for e in [&on, &off] {
                        if evaluate::check(e, &names, pack, &mut cost)? != Type::Bool {
                            return Err(Error::Field("hysteresis".into()));
                        }
                    }
                    triggers.push(Trigger::Hysteresis(on, off));
                }
            }
        }
        let condition = r["result"]["condition"]
            .as_str()
            .map(|s| expr(s, policy))
            .transpose()?;
        if let Some(e) = &condition
            && evaluate::check(e, &names, pack, &mut cost)? != Type::Bool
        {
            return Err(Error::Field("result.condition".into()));
        }
        let value = r["result"]["value"]
            .as_str()
            .map(|s| expr(s, policy))
            .transpose()?;
        if let Some(e) = &value {
            evaluate::check(e, &names, pack, &mut cost)?;
        }
        for expression in condition
            .iter()
            .chain(value.iter())
            .chain(selector.iter())
            .chain(lets.iter().map(|(_, e)| e))
        {
            crate::world::expand(
                expression,
                &lets,
                &mut policy.expression_cost.clone(),
                policy.expression_depth,
            )?;
        }
        let mut actions = Vec::new();
        if let Some(values) = r["actions"].as_array() {
            for a in values {
                let early = a["act"] == "early";
                let valid_for = millis(a, "valid_for", late)?;
                if !early && valid_for < late {
                    return Err(Error::Field("valid_for must cover late_up_to".into()));
                }
                let (operation, parameters) = a["do"]
                    .as_object()
                    .and_then(|v| v.iter().next())
                    .ok_or_else(|| Error::Field("action.do".into()))?;
                actions.push(Action {
                    name: text(a, "name")?.into(),
                    enter: a["on"] == "enter",
                    early,
                    operation: operation.clone(),
                    parameters: parameters.clone(),
                    cooldown: millis(a, "cooldown", 0)?,
                    valid_for,
                });
            }
        }
        fn expression_horizon(e: &Expression) -> i64 {
            match e {
                Expression::Atom(s) => evaluate::duration(s).unwrap_or(0),
                Expression::Unary(_, e) => expression_horizon(e),
                Expression::Binary(_, a, b) => expression_horizon(a).max(expression_horizon(b)),
                Expression::Call(_, args) => args
                    .iter()
                    .map(|(_, e)| expression_horizon(e))
                    .max()
                    .unwrap_or(0),
            }
        }
        for e in condition
            .iter()
            .chain(value.iter())
            .chain(lets.iter().map(|(_, e)| e))
            .chain(selector.iter())
            .chain(triggers.iter().flat_map(|t| match t {
                Trigger::Rise(e) | Trigger::Fall(e) => vec![e],
                Trigger::Hysteresis(on, off) => vec![on, off],
                _ => Vec::new(),
            }))
        {
            horizon = horizon.max(expression_horizon(e));
        }
        horizon = horizon
            .checked_add(late)
            .ok_or(Error::Policy("retention horizon"))?;
        let rate = inputs
            .keys()
            .map(|name| {
                u128::from(
                    policy
                        .input_rates
                        .get(&format!("{}.{}", id.as_str(), name))
                        .copied()
                        .unwrap_or(policy.input_rate),
                )
            })
            .sum::<u128>();
        let samples = u128::try_from(horizon)
            .unwrap_or(u128::MAX)
            .saturating_mul(rate)
            .saturating_mul(policy.instances_per_rule as u128)
            .div_ceil(1000);
        // The same configured cell estimate also charges resident trigger values,
        // incident/cooldown state and pending window revisions, not just readings.
        let pending = if windows.is_empty() {
            1u128.saturating_add((late as u128).saturating_mul(rate).div_ceil(1000))
        } else {
            windows
                .values()
                .map(|w| {
                    (w.span.saturating_add(late) as u128)
                        .div_ceil(w.interval as u128)
                        .saturating_add(1)
                })
                .sum()
        };
        let cells = pending
            .saturating_add(inputs.len() as u128)
            .saturating_add(triggers.len() as u128)
            .saturating_add(actions.len() as u128)
            .saturating_add(2)
            .saturating_mul(policy.instances_per_rule as u128);
        let needed = usize::try_from(
            samples
                .saturating_add(cells)
                .saturating_mul(policy.sample_bytes as u128),
        )
        .unwrap_or(usize::MAX);
        if needed > policy.rule_state_budget
            || needed > policy.checkpoint_bytes
            || samples > policy.samples_per_rule as u128
        {
            return Err(Error::State {
                needed,
                limit: policy.rule_state_budget.min(policy.checkpoint_bytes),
            });
        }
        let canonical = rule.canonical_yaml()?;
        let binding_canonical = binding.canonical_yaml()?;
        Ok(Self {
            expression_depth: policy.expression_depth,
            carry_over: r["carry_over"].as_bool().unwrap_or(false),
            site: kyubi_rules_contract::rules::SiteId::new(text(b, "site")?)?,
            names: external_names,
            id,
            version,
            definition: definition_hash(&canonical),
            binding: binding_hash(&binding_canonical),
            kind: text(scope, "kind")?.into(),
            across,
            selector,
            inputs,
            lets,
            bindings,
            windows,
            triggers,
            late,
            condition,
            value,
            result_kind: text(&r["result"], "kind")?.into(),
            actions,
            horizon,
            canonical,
            binding_canonical,
        })
    }
    /// Stable rule identity.
    pub fn id(&self) -> &RuleId {
        &self.id
    }
    /// Definition hash used by the frozen result identity function.
    pub fn definition(&self) -> Hash32 {
        self.definition
    }
}
/// Topological plan order, with no ambient graph or hardcoded rule list.
/// # Errors
/// Refuses missing chained inputs, cycles, too many rules and excess dependency depth.
pub fn order(plans: &[Plan], policy: &Policy) -> Result<Vec<usize>, Error> {
    if plans.len() > policy.rules {
        return Err(Error::Policy("rules"));
    }
    let result = ready(plans, policy);
    if result.len() == plans.len() {
        return Ok(result);
    }
    Err(Error::Cycle(
        plans
            .iter()
            .enumerate()
            .filter(|(i, _)| !result.contains(i))
            .map(|(_, p)| p.id.as_str())
            .collect::<Vec<_>>()
            .join(","),
    ))
}

// Kahn traversal of the complete captured graph. Unresolved components never
// prevent independent components from running.
pub(crate) fn ready(plans: &[Plan], policy: &Policy) -> Vec<usize> {
    let mut completed = BTreeSet::new();
    let mut result = Vec::new();
    for _ in 0..policy.expression_depth {
        let before = result.len();
        for (index, plan) in plans.iter().enumerate() {
            if completed.contains(plan.id.as_str()) {
                continue;
            }
            if plan
                .inputs
                .values()
                .filter_map(|i| i.of["result"].as_str())
                .all(|id| completed.contains(id))
            {
                completed.insert(plan.id.as_str());
                result.push(index);
            }
        }
        if result.len() == plans.len() {
            return result;
        }
        if result.len() == before {
            break;
        }
    }
    result
}

// Identify cycle members separately from rules merely waiting for a missing input.
pub(crate) fn cyclic(plans: &[Plan]) -> BTreeSet<String> {
    let edges = plans
        .iter()
        .map(|p| {
            (
                p.id.as_str(),
                p.inputs
                    .values()
                    .filter_map(|i| i.of["result"].as_str())
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut cycles = BTreeSet::new();
    for start in edges.keys() {
        let mut pending = edges.get(start).cloned().unwrap_or_default();
        let mut visited = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if id == *start {
                cycles.insert((*start).to_owned());
                break;
            }
            if visited.insert(id) {
                pending.extend(edges.get(id).into_iter().flatten().copied());
            }
        }
    }
    cycles
}
