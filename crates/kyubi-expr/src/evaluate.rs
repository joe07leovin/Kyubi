//! Pure bounded expressions. Temporal functions ask the same event-time view as literals.
use crate::logic;
use kyubi_rules_contract::rules::{Finite, Quality, Truth, Value};
use kyubi_rules_lang::{expression::Expression, pack::Pack};
use std::collections::BTreeMap;

/// Value and quality of the evidence that actually decides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluated {
    /// Unknown is explicit, never a numeric zero.
    pub value: Value,
    /// Quality of the deciding evidence.
    pub quality: Quality,
}
impl Evaluated {
    /// A known, good literal.
    pub fn good(value: Value) -> Self {
        Self {
            value,
            quality: Quality::Good,
        }
    }
    /// Unavailable or invalid arithmetic.
    pub fn unknown() -> Self {
        Self::good(Value::Unknown)
    }
    /// A Boolean decision, preserving unknown.
    pub fn truth(&self) -> Truth {
        match self.value {
            Value::Bool(true) => Truth::True,
            Value::Bool(false) => Truth::False,
            _ => Truth::Unknown,
        }
    }
    /// Whether the value was decided without unknown evidence.
    pub fn complete(&self) -> bool {
        self.value != Value::Unknown
    }
    fn boolean(truth: Truth, quality: Quality) -> Self {
        Self {
            value: match truth {
                Truth::True => Value::Bool(true),
                Truth::False => Value::Bool(false),
                Truth::Unknown => Value::Unknown,
            },
            quality,
        }
    }
}
/// One finite time series member in event-time order, with merged-order tie breaking.
#[derive(Debug, Clone)]
pub struct Sample {
    /// Event time, milliseconds UTC.
    pub at: i64,
    /// Total merged order, used for reproducible floating-point summation.
    pub order: u64,
    /// Converted value or unknown at a gap/bad reading.
    pub value: Evaluated,
}
/// Read-only event-time resolver. Implementations read captured records, never ambient state.
pub trait View {
    /// Earliest event time whose continuous state can be proved after recovery.
    fn history_start(&self) -> Option<i64> {
        None
    }
    /// Captured selection members for explicit set aggregates; empty outside across.
    fn members(&self, _at: i64, _cost: &mut usize) -> Result<Vec<Box<dyn View + '_>>, Error> {
        Ok(Vec::new())
    }
    /// Stable member identity for unavailable-input diagnostics.
    fn member_name(&self) -> Option<&str> {
        None
    }
    /// Resolve a semantic name at an event time, including sample hold and settings.
    fn value(&self, name: &str, at: i64) -> Evaluated;
    /// Resolve a value with a merged-order ceiling for event-time ties.
    fn ordered_value(&self, name: &str, at: i64, _order: u64) -> Evaluated {
        self.value(name, at)
    }
    /// Recorded samples within the inclusive range, in merged order.
    fn samples(&self, name: &str, start: i64, end: i64) -> Vec<Sample>;
    /// Every change boundary, including hold expiry, used by held and integration.
    fn boundaries(&self, start: i64, end: i64) -> Vec<i64>;
    /// Declared named window ending at `at`.
    fn window(&self, name: &str, at: i64) -> Option<(i64, i64)>;
    /// Counter maximum and reset threshold in the input's canonical unit.
    fn counter(&self, name: &str) -> Option<(Value, Value)>;
    /// Map a raw input value to the pack's open state vocabulary.
    fn state(&self, name: &str, value: &Value) -> Option<String>;
    /// Resolve a state using the catalogue effective at this boundary.
    fn state_at(&self, name: &str, value: &Value, _at: i64) -> Option<String> {
        self.state(name, value)
    }
}
/// Checked expression refusals retain the original parser/catalogue causes.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Parser admission failure.
    #[error(transparent)]
    Syntax(#[from] kyubi_rules_lang::expression::Error),
    /// Unit check failure.
    #[error(transparent)]
    Unit(#[from] kyubi_rules_lang::pack::Error),
    /// Invalid duration or overflow.
    #[error("invalid or overflowing duration: {0}")]
    Duration(String),
    /// Unknown or incorrectly called function.
    #[error("invalid expression function or arity: {0}")]
    Function(String),
    /// Unknown binding or type mismatch.
    #[error("expression type mismatch: {0}")]
    Type(String),
    /// Work is bounded before and during evaluation.
    #[error("expression cost budget exceeded")]
    Cost,
}
/// An expression's checked type. Units remain catalogue data.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Type {
    /// Three-valued Boolean.
    Bool,
    /// Scalar quantity; empty unit is a dimensionless number literal.
    Number(String),
    /// Literal text or stable thing id.
    Text,
    /// Duration or named window handle.
    Window,
}
/// Parse an elapsed duration without rounding a fraction smaller than a millisecond.
/// # Errors
/// Refuses unsupported units, negative/overflowing values and sub-millisecond precision.
pub fn duration(text: &str) -> Result<i64, Error> {
    let (number, scale) = match text.as_bytes().last() {
        Some(b's') => (&text[..text.len() - 1], 1_000i64),
        Some(b'm') => (&text[..text.len() - 1], 60_000),
        Some(b'h') => (&text[..text.len() - 1], 3_600_000),
        Some(b'd') => (&text[..text.len() - 1], 86_400_000),
        _ => return Err(Error::Duration(text.into())),
    };
    let bad = || Error::Duration(text.into());
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    if whole.is_empty()
        || !whole.bytes().all(|c| c.is_ascii_digit())
        || !fraction.bytes().all(|c| c.is_ascii_digit())
    {
        return Err(bad());
    }
    let whole = whole
        .parse::<i64>()
        .map_err(|_| bad())?
        .checked_mul(scale)
        .ok_or_else(bad)?;
    let divisor = 10i64
        .checked_pow(u32::try_from(fraction.len()).map_err(|_| bad())?)
        .ok_or_else(bad)?;
    let numerator = if fraction.is_empty() {
        0
    } else {
        fraction
            .parse::<i64>()
            .map_err(|_| bad())?
            .checked_mul(scale)
            .ok_or_else(bad)?
    };
    if numerator % divisor != 0 {
        return Err(bad());
    }
    whole.checked_add(numerator / divisor).ok_or_else(bad)
}
fn number(value: &Value) -> Option<(f64, &str)> {
    match value {
        Value::Integer(v, u) => Some((*v as f64, u)),
        Value::Quantity(v, u) => Some((v.get(), u)),
        _ => None,
    }
}
fn finite(value: f64, unit: &str) -> Value {
    Finite::new(value)
        .map(|v| Value::Quantity(v, unit.into()))
        .unwrap_or(Value::Unknown)
}
fn quality(a: Quality, b: Quality) -> Quality {
    if a == Quality::Uncertain || b == Quality::Uncertain {
        Quality::Uncertain
    } else {
        Quality::Good
    }
}
fn compatible(pack: &Pack, a: &str, b: &str) -> Result<(), Error> {
    if a == b || a.is_empty() || b.is_empty() {
        return Ok(());
    }
    pack.convert(0.0, a, b)?;
    Ok(())
}
// Compound relationships are explicit catalogue entries/aliases. The engine knows
// arithmetic syntax and clock seconds, never a table of physical dimensions.
fn product_unit(
    pack: &Pack,
    left: &str,
    right: &str,
    divide: bool,
) -> Result<(String, f64), Error> {
    if right.is_empty() || right == "1" {
        return Ok((left.into(), 1.0));
    }
    if !divide && (left.is_empty() || left == "1") {
        return Ok((right.into(), 1.0));
    }
    if divide && left == right {
        return Ok((String::new(), 1.0));
    }
    let (_, b) = pack.resolve(right)?;
    let a = if left.is_empty() {
        None
    } else {
        Some(pack.resolve(left)?.1)
    };
    if b.offset != 0.0 || a.is_some_and(|a| a.offset != 0.0) {
        return Err(Error::Type("affine compound quantity".into()));
    }
    let af = a.map(|a| a.factor).unwrap_or(1.0);
    if let Ok((_, one)) = pack.resolve("1") {
        if b.dimension == one.dimension {
            return Ok((
                left.into(),
                if divide {
                    one.factor / b.factor
                } else {
                    b.factor / one.factor
                },
            ));
        }
        if !divide && a.is_some_and(|a| a.dimension == one.dimension) {
            return Ok((right.into(), af / one.factor));
        }
    }
    if divide && a.is_some_and(|a| a.dimension == b.dimension) {
        return Ok((String::new(), af / b.factor));
    }
    let expression = format!(
        "({}){}({right})",
        if left.is_empty() { "1" } else { left },
        if divide { "/" } else { "." }
    );
    let (unit, result) = pack.resolve(&expression)?;
    if result.offset != 0.0 {
        return Err(Error::Type("affine compound quantity".into()));
    }
    let factor = if divide {
        af / b.factor / result.factor
    } else {
        af * b.factor / result.factor
    };
    if !factor.is_finite() {
        return Err(Error::Type("compound conversion overflow".into()));
    }
    Ok((unit.into(), factor))
}
/// Verify every name, function and unit before admitting execution.
/// # Errors
/// Refuses unknown names, illegal arities, incompatible units and excess AST work.
pub fn check(
    tree: &Expression,
    names: &BTreeMap<String, Type>,
    pack: &Pack,
    cost: &mut usize,
) -> Result<Type, Error> {
    *cost = cost.checked_sub(1).ok_or(Error::Cost)?;
    match tree {
        Expression::Atom(s) => {
            if matches!(s.as_str(), "true" | "false" | "unknown") {
                return Ok(Type::Bool);
            }
            if s.parse::<f64>().is_ok_and(f64::is_finite) {
                return Ok(Type::Number(String::new()));
            }
            if s.starts_with(['\'', '"']) {
                return Ok(Type::Text);
            }
            if duration(s).is_ok() {
                return Ok(Type::Window);
            }
            names
                .get(s)
                .cloned()
                .ok_or_else(|| Error::Type(format!("unknown name {s}")))
        }
        Expression::Unary(op, a) => {
            let ty = check(a, names, pack, cost)?;
            if (matches!(op.as_str(), "not" | "!") && ty == Type::Bool)
                || (matches!(op.as_str(), "-" | "+") && matches!(ty, Type::Number(_)))
            {
                Ok(ty)
            } else {
                Err(Error::Type(op.clone()))
            }
        }
        Expression::Binary(op, a, b) => {
            let a = check(a, names, pack, cost)?;
            let b = check(b, names, pack, cost)?;
            match (op.as_str(), &a, &b) {
                ("and" | "or" | "xor" | "&&" | "||", Type::Bool, Type::Bool) => Ok(Type::Bool),
                ("==" | "!=", a, b) if a == b => Ok(Type::Bool),
                (op, Type::Number(au), Type::Number(bu)) => {
                    if matches!(op, "*" | "/") {
                        return Ok(Type::Number(product_unit(pack, au, bu, op == "/")?.0));
                    }
                    compatible(pack, au, bu)?;
                    match op {
                        "<" | ">" | "<=" | ">=" | "==" | "!=" => Ok(Type::Bool),
                        "+" | "-" => Ok(if au.is_empty() { b } else { a }),
                        _ => Err(Error::Type(op.into())),
                    }
                }
                _ => Err(Error::Type(op.clone())),
            }
        }
        Expression::Call(name, args) => {
            if args.iter().any(|(n, _)| n.as_deref() == Some("over")) {
                if !matches!(
                    name.as_str(),
                    "sum" | "mean" | "min" | "max" | "count" | "any" | "all" | "none"
                ) || args.len() != 2
                {
                    return Err(Error::Function(name.clone()));
                }
                let over = args
                    .iter()
                    .find(|(n, _)| n.as_deref() == Some("over"))
                    .map(|(_, e)| e);
                if over.and_then(atom) != Some("things") {
                    return Err(Error::Type("set must be things".into()));
                }
                let of = args
                    .iter()
                    .find(|(n, _)| n.as_deref() == Some("of"))
                    .ok_or_else(|| Error::Function(name.clone()))?;
                let ty = check(&of.1, names, pack, cost)?;
                return if matches!(name.as_str(), "any" | "all" | "none") {
                    if ty != Type::Bool {
                        return Err(Error::Type(name.clone()));
                    }
                    Ok(Type::Bool)
                } else if name == "count" {
                    Ok(Type::Number(String::new()))
                } else {
                    Ok(ty)
                };
            }
            let arity = args.len();
            let legal = match name.as_str() {
                "held" | "within" | "flatline" => {
                    if name == "held" {
                        arity == 2
                    } else {
                        arity == 3
                    }
                }
                "not" | "age" => arity == 1,
                "last" | "previous" => (1..=2).contains(&arity),
                "any" | "all" | "none" => arity > 0,
                "at_least" => arity > 1,
                "sum" | "mean" | "min" | "max" | "count" | "first" | "stddev" | "range"
                | "time_weighted_mean" | "integral" | "delta" | "rate" | "rate_of_change"
                | "deviation_from" | "deadband_changed" => arity == 2,
                "percentile" | "time_in" | "count_of" | "mean_time_between" | "mean_time_in" => {
                    arity == 3
                }
                "transitions" => arity == 4,
                _ => false,
            };
            if !legal {
                return Err(Error::Function(name.clone()));
            }
            let types = args
                .iter()
                .map(|(_, e)| check(e, names, pack, cost))
                .collect::<Result<Vec<_>, _>>()?;
            let first = types
                .first()
                .cloned()
                .ok_or_else(|| Error::Function(name.clone()))?;
            let fail = || Error::Type(name.clone());
            let window_arg = match name.as_str() {
                "held" | "flatline" | "sum" | "mean" | "min" | "max" | "count" | "first"
                | "stddev" | "range" | "time_weighted_mean" | "integral" | "delta" | "rate"
                | "rate_of_change" | "percentile" => Some(1),
                "last" | "previous" if types.len() == 2 => Some(1),
                "time_in" | "count_of" | "mean_time_between" | "mean_time_in" => Some(2),
                "transitions" => Some(3),
                _ => None,
            };
            if window_arg.is_some_and(|i| types.get(i) != Some(&Type::Window)) {
                return Err(fail());
            }
            if name == "at_least" && !matches!(types[0], Type::Number(ref unit) if unit.is_empty())
            {
                return Err(fail());
            }
            if matches!(
                name.as_str(),
                "within" | "deviation_from" | "deadband_changed" | "flatline"
            ) {
                let Type::Number(unit) = &first else {
                    return Err(fail());
                };
                for (i, ty) in types.iter().enumerate().skip(1) {
                    if name == "flatline" && i == 1 {
                        continue;
                    }
                    let Type::Number(other) = ty else {
                        return Err(fail());
                    };
                    compatible(pack, unit, other)?;
                }
            }
            if matches!(
                name.as_str(),
                "time_in" | "count_of" | "mean_time_between" | "mean_time_in" | "transitions"
            ) && (types[1] != Type::Text || (name == "transitions" && types[2] != Type::Text))
            {
                return Err(fail());
            }
            if name == "percentile"
                && !matches!(types[2], Type::Number(ref unit) if unit.is_empty())
            {
                return Err(fail());
            }
            if matches!(
                name.as_str(),
                "sum"
                    | "mean"
                    | "min"
                    | "max"
                    | "stddev"
                    | "range"
                    | "time_weighted_mean"
                    | "integral"
                    | "delta"
                    | "rate"
                    | "rate_of_change"
                    | "percentile"
            ) && !matches!(first, Type::Number(_))
            {
                return Err(fail());
            }
            match name.as_str() {
                "held" | "not" | "any" | "all" | "none" | "at_least" => {
                    let skip = usize::from(name == "at_least");
                    let end = if name == "held" { 1 } else { types.len() };
                    if types[skip..end].iter().any(|t| t != &Type::Bool) {
                        return Err(Error::Type(name.clone()));
                    }
                    Ok(Type::Bool)
                }
                "within" | "flatline" | "deadband_changed" => Ok(Type::Bool),
                "count" | "count_of" | "transitions" => Ok(Type::Number(String::new())),
                "age" => Ok(Type::Number(pack.resolve("ms")?.0.into())),
                "time_in" | "mean_time_between" | "mean_time_in" => {
                    Ok(Type::Number(pack.resolve("s")?.0.into()))
                }
                "integral" | "rate" | "rate_of_change" => {
                    let Type::Number(unit) = first else {
                        return Err(fail());
                    };
                    pack.resolve("s")?;
                    Ok(Type::Number(
                        product_unit(pack, &unit, "s", name != "integral")?.0,
                    ))
                }
                _ => Ok(first),
            }
        }
    }
}
/// Evaluate against an immutable event-time view. Exhausting work returns a typed refusal.
/// # Errors
/// Returns Cost when the caller's remaining work budget is exhausted; arithmetic faults are unknown.
pub fn evaluate(
    tree: &Expression,
    view: &dyn View,
    pack: &Pack,
    at: i64,
    cost: &mut usize,
) -> Result<Evaluated, Error> {
    *cost = cost.checked_sub(1).ok_or(Error::Cost)?;
    match tree {
        Expression::Atom(s) => Ok(match s.as_str() {
            "true" => Evaluated::good(Value::Bool(true)),
            "false" => Evaluated::good(Value::Bool(false)),
            "unknown" => Evaluated::unknown(),
            _ => {
                if let Ok(v) = s.parse::<i64>() {
                    Evaluated::good(Value::Integer(v, String::new()))
                } else if !s.contains(['.', 'e', 'E'])
                    && s.trim_start_matches(['+', '-'])
                        .bytes()
                        .all(|c| c.is_ascii_digit())
                {
                    Evaluated::unknown()
                } else if let Ok(v) = s.parse::<f64>() {
                    Evaluated::good(finite(v, ""))
                } else if s.starts_with(['\'', '"']) {
                    match s.get(1..s.len().saturating_sub(1)) {
                        Some(text)
                            if s.len() >= 2 && s.as_bytes().first() == s.as_bytes().last() =>
                        {
                            Evaluated::good(Value::Text(text.into()))
                        }
                        _ => Evaluated::unknown(),
                    }
                } else {
                    view.value(s, at)
                }
            }
        }),
        Expression::Unary(op, a) => {
            let a = evaluate(a, view, pack, at, cost)?;
            Ok(match op.as_str() {
                "not" | "!" => Evaluated::boolean(logic::not(a.truth()), a.quality),
                "+" => a,
                "-" => Evaluated {
                    value: match &a.value {
                        Value::Integer(v, u) => v
                            .checked_neg()
                            .map(|v| Value::Integer(v, u.clone()))
                            .unwrap_or(Value::Unknown),
                        _ => number(&a.value)
                            .map(|(v, u)| finite(-v, u))
                            .unwrap_or(Value::Unknown),
                    },
                    quality: a.quality,
                },
                _ => Evaluated::unknown(),
            })
        }
        Expression::Binary(op, a, b) => {
            let a = evaluate(a, view, pack, at, cost)?;
            // A deciding known operand also decides completeness and quality.
            if matches!(op.as_str(), "and" | "&&") && a.truth() == Truth::False
                || matches!(op.as_str(), "or" | "||") && a.truth() == Truth::True
            {
                return Ok(a);
            }
            let b = evaluate(b, view, pack, at, cost)?;
            Ok(binary(op, a, b, pack))
        }
        Expression::Call(name, args) => call(name, args, view, pack, at, cost),
    }
}
fn binary(op: &str, a: Evaluated, b: Evaluated, pack: &Pack) -> Evaluated {
    let q = quality(a.quality, b.quality);
    match op {
        "and" | "&&" => {
            return Evaluated::boolean(
                logic::and(a.truth(), b.truth()),
                if b.truth() == Truth::False {
                    b.quality
                } else {
                    q
                },
            );
        }
        "or" | "||" => {
            return Evaluated::boolean(
                logic::or(a.truth(), b.truth()),
                if b.truth() == Truth::True {
                    b.quality
                } else {
                    q
                },
            );
        }
        "xor" => return Evaluated::boolean(logic::xor(a.truth(), b.truth()), q),
        _ => {}
    }
    if !a.complete() || !b.complete() {
        return Evaluated::unknown();
    }
    let (Some((av, au)), Some((mut bv, bu))) = (number(&a.value), number(&b.value)) else {
        return match op {
            "==" => Evaluated {
                value: Value::Bool(a.value == b.value),
                quality: q,
            },
            "!=" => Evaluated {
                value: Value::Bool(a.value != b.value),
                quality: q,
            },
            _ => Evaluated::unknown(),
        };
    };
    if matches!(op, "*" | "/") {
        let Ok((unit, factor)) = product_unit(pack, au, bu, op == "/") else {
            return Evaluated::unknown();
        };
        let value = if op == "*" && factor == 1.0 {
            if let (Value::Integer(x, _), Value::Integer(y, _)) = (&a.value, &b.value) {
                x.checked_mul(*y)
                    .map(|v| Value::Integer(v, unit))
                    .unwrap_or(Value::Unknown)
            } else {
                finite(av * bv, &unit)
            }
        } else {
            finite((if op == "/" { av / bv } else { av * bv }) * factor, &unit)
        };
        return Evaluated { value, quality: q };
    }
    if au != bu && !au.is_empty() && !bu.is_empty() {
        let Ok(converted) = pack.convert(bv, bu, au) else {
            return Evaluated::unknown();
        };
        bv = converted.get();
    }
    let unit = if au.is_empty() { bu } else { au };
    // Exact integer arithmetic/comparison must not pass through f64 (>2^53).
    let value = if let (Value::Integer(x, u), Value::Integer(y, v)) = (&a.value, &b.value)
        && (u == v || u.is_empty() || v.is_empty())
    {
        match op {
            "+" => x.checked_add(*y).map(|n| Value::Integer(n, unit.into())),
            "-" => x.checked_sub(*y).map(|n| Value::Integer(n, unit.into())),
            "*" => x.checked_mul(*y).map(|n| Value::Integer(n, unit.into())),
            "==" => Some(Value::Bool(x == y)),
            "!=" => Some(Value::Bool(x != y)),
            "<" => Some(Value::Bool(x < y)),
            "<=" => Some(Value::Bool(x <= y)),
            ">" => Some(Value::Bool(x > y)),
            ">=" => Some(Value::Bool(x >= y)),
            "/" => Some(finite(av / bv, if bu.is_empty() { unit } else { "" })),
            _ => None,
        }
        .unwrap_or(Value::Unknown)
    } else {
        match op {
            "+" => finite(av + bv, unit),
            "-" => finite(av - bv, unit),
            "*" => finite(av * bv, unit),
            "/" => finite(av / bv, if bu.is_empty() { unit } else { "" }),
            "==" => Value::Bool(av == bv),
            "!=" => Value::Bool(av != bv),
            "<" => Value::Bool(av < bv),
            "<=" => Value::Bool(av <= bv),
            ">" => Value::Bool(av > bv),
            ">=" => Value::Bool(av >= bv),
            _ => Value::Unknown,
        }
    };
    Evaluated { value, quality: q }
}
fn atom(expression: &Expression) -> Option<&str> {
    if let Expression::Atom(s) = expression {
        Some(s)
    } else {
        None
    }
}
fn span(expression: &Expression, view: &dyn View, at: i64) -> Option<(i64, i64)> {
    let name = atom(expression)?;
    if let Ok(ms) = duration(name) {
        Some((at.checked_sub(ms)?, at))
    } else {
        view.window(name.strip_prefix("window.").unwrap_or(name), at)
    }
}
fn call(
    name: &str,
    args: &[(Option<String>, Expression)],
    view: &dyn View,
    pack: &Pack,
    at: i64,
    cost: &mut usize,
) -> Result<Evaluated, Error> {
    if args.iter().any(|(n, _)| n.as_deref() == Some("over")) {
        let Some((_, expression)) = args.iter().find(|(n, _)| n.as_deref() == Some("of")) else {
            return Ok(Evaluated::unknown());
        };
        let members = view.members(at, cost)?;
        let values = members
            .iter()
            .map(|m| evaluate(expression, m.as_ref(), pack, at, cost))
            .collect::<Result<Vec<_>, _>>()?;
        if values.iter().any(|v| !v.complete()) {
            return Ok(Evaluated::unknown());
        }
        if matches!(name, "any" | "all" | "none") {
            let truth = logic::at_least(
                if name == "all" { values.len() } else { 1 },
                values.iter().map(Evaluated::truth),
            );
            return Ok(Evaluated::boolean(
                if name == "none" {
                    logic::not(truth)
                } else {
                    truth
                },
                values
                    .iter()
                    .fold(Quality::Good, |q, v| quality(q, v.quality)),
            ));
        }
        if values.iter().any(|v| !v.complete()) {
            return Ok(Evaluated::unknown());
        }
        if name == "count" {
            return Ok(Evaluated::good(Value::Integer(
                i64::try_from(values.len()).unwrap_or(i64::MAX),
                String::new(),
            )));
        }
        if values.is_empty() {
            return Ok(if name == "sum" {
                Evaluated::good(Value::Integer(0, String::new()))
            } else {
                Evaluated::unknown()
            });
        }
        let mut result = values[0].clone();
        for value in &values[1..] {
            result = match name {
                "min" | "max" => {
                    if binary(
                        if name == "min" { "<" } else { ">" },
                        value.clone(),
                        result.clone(),
                        pack,
                    )
                    .truth()
                        == Truth::True
                    {
                        value.clone()
                    } else {
                        result
                    }
                }
                _ => binary("+", result, value.clone(), pack),
            };
        }
        if name == "mean" {
            result = binary(
                "/",
                result,
                Evaluated::good(Value::Integer(values.len() as i64, String::new())),
                pack,
            );
        }
        return Ok(result);
    }
    let Some((_, first)) = args.first() else {
        return Ok(Evaluated::unknown());
    };
    if matches!(name, "not" | "any" | "all" | "none" | "at_least") {
        let mut offset = 0;
        let mut required = if name == "all" { args.len() } else { 1 };
        if name == "at_least" {
            let v = evaluate(first, view, pack, at, cost)?;
            let Value::Integer(n, _) = v.value else {
                return Ok(Evaluated::unknown());
            };
            let Ok(n) = usize::try_from(n) else {
                return Ok(Evaluated::unknown());
            };
            required = n;
            offset = 1;
        }
        let values = args[offset..]
            .iter()
            .map(|(_, e)| evaluate(e, view, pack, at, cost))
            .collect::<Result<Vec<_>, _>>()?;
        let mut result = logic::at_least(required, values.iter().map(Evaluated::truth));
        if matches!(name, "none" | "not") {
            result = logic::not(result);
        }
        return Ok(Evaluated::boolean(
            result,
            values
                .iter()
                .fold(Quality::Good, |q, v| quality(q, v.quality)),
        ));
    }
    if name == "held" {
        let Some((start, end)) = args.get(1).and_then(|(_, e)| span(e, view, at)) else {
            return Ok(Evaluated::unknown());
        };
        if view.history_start().is_some_and(|floor| start < floor) {
            return Ok(Evaluated::unknown());
        }
        let mut boundaries = view.boundaries(start, end);
        boundaries.extend([start, end]);
        boundaries.sort();
        boundaries.dedup();
        let mut q = Quality::Good;
        let mut false_seen = false;
        for t in boundaries {
            let v = evaluate(first, view, pack, t, cost)?;
            q = quality(q, v.quality);
            match v.truth() {
                Truth::Unknown => return Ok(Evaluated::unknown()),
                Truth::False => false_seen = true,
                Truth::True => {}
            }
        }
        return Ok(Evaluated::boolean(
            if false_seen {
                Truth::False
            } else {
                Truth::True
            },
            q,
        ));
    }
    if name == "flatline" {
        let Some((start, end)) = args.get(1).and_then(|(_, e)| span(e, view, at)) else {
            return Ok(Evaluated::unknown());
        };
        let Some((_, band)) = args.get(2) else {
            return Ok(Evaluated::unknown());
        };
        let mut boundaries = view.boundaries(start, end);
        boundaries.extend([start, end]);
        boundaries.sort_unstable();
        boundaries.dedup();
        let mut minimum: Option<Evaluated> = None;
        let mut maximum: Option<Evaluated> = None;
        for t in boundaries {
            let v = evaluate(first, view, pack, t, cost)?;
            if !v.complete() {
                return Ok(Evaluated::unknown());
            }
            if minimum
                .as_ref()
                .is_none_or(|m| binary("<", v.clone(), m.clone(), pack).truth() == Truth::True)
            {
                minimum = Some(v.clone());
            }
            if maximum
                .as_ref()
                .is_none_or(|m| binary(">", v.clone(), m.clone(), pack).truth() == Truth::True)
            {
                maximum = Some(v);
            }
        }
        let band = evaluate(band, view, pack, at, cost)?;
        return Ok(binary(
            "<=",
            binary(
                "-",
                maximum.unwrap_or_else(Evaluated::unknown),
                minimum.unwrap_or_else(Evaluated::unknown),
                pack,
            ),
            band,
            pack,
        ));
    }
    if matches!(name, "within" | "deviation_from" | "deadband_changed") {
        let a = evaluate(first, view, pack, at, cost)?;
        let Some((_, second)) = args.get(1) else {
            return Ok(Evaluated::unknown());
        };
        let b = if name == "deadband_changed" {
            atom(first)
                .map(|n| view.samples(n, i64::MIN, at))
                .and_then(|s| s.iter().rev().nth(1).cloned())
                .map(|s| s.value)
                .unwrap_or_else(Evaluated::unknown)
        } else {
            evaluate(second, view, pack, at, cost)?
        };
        let d = binary("-", a, b, pack);
        if name == "deviation_from" {
            return Ok(d);
        }
        let band = if name == "within" {
            args.get(2).map(|(_, e)| e)
        } else {
            Some(second)
        };
        let Some(band) = band else {
            return Ok(Evaluated::unknown());
        };
        let band = evaluate(band, view, pack, at, cost)?;
        let abs = Evaluated {
            value: number(&d.value)
                .map(|(v, u)| finite(v.abs(), u))
                .unwrap_or(Value::Unknown),
            quality: d.quality,
        };
        return Ok(binary(
            if name == "within" { "<=" } else { ">" },
            abs,
            band,
            pack,
        ));
    }
    let input = atom(first).unwrap_or("");
    if args.len() == 1 {
        if name == "last" {
            return Ok(view.value(input, at));
        }
        let samples = view.samples(input, i64::MIN, at);
        return Ok(match name {
            "previous" => samples
                .iter()
                .rev()
                .nth(1)
                .map(|s| s.value.clone())
                .unwrap_or_else(Evaluated::unknown),
            "age" => samples
                .last()
                .and_then(|s| at.checked_sub(s.at))
                .map(|v| Evaluated::good(Value::Integer(v, "ms".into())))
                .unwrap_or_else(Evaluated::unknown),
            _ => Evaluated::unknown(),
        });
    }
    let window_arg = if matches!(
        name,
        "time_in" | "count_of" | "mean_time_in" | "mean_time_between" | "transitions"
    ) {
        args.last()
    } else {
        args.get(1)
    };
    let Some((start, end)) = window_arg.and_then(|(_, e)| span(e, view, at)) else {
        return Ok(Evaluated::unknown());
    };
    let mut samples = if input.is_empty() {
        let mut names = Vec::new();
        references(first, &mut names);
        let mut samples = names
            .into_iter()
            .flat_map(|n| view.samples(n, start, end))
            .collect::<Vec<_>>();
        samples.sort_by_key(|s| s.order);
        samples.dedup_by_key(|s| s.order);
        for sample in &mut samples {
            sample.value = evaluate(
                first,
                &OrderedView {
                    view,
                    order: sample.order,
                },
                pack,
                sample.at,
                cost,
            )?;
        }
        samples
    } else {
        view.samples(input, start, end)
    };
    *cost = cost.checked_sub(samples.len()).ok_or(Error::Cost)?;
    samples.sort_by_key(|s| s.order);
    let mut q = samples
        .iter()
        .fold(Quality::Good, |q, s| quality(q, s.value.quality));
    if samples.iter().any(|s| !s.value.complete()) {
        return Ok(Evaluated::unknown());
    }
    if matches!(
        name,
        "time_weighted_mean"
            | "integral"
            | "time_in"
            | "count_of"
            | "mean_time_in"
            | "mean_time_between"
            | "transitions"
    ) {
        let mut times = view.boundaries(start, end);
        times.extend([start, end]);
        times.sort();
        times.dedup();
        let mut total = 0.0;
        let mut unit = String::new();
        let mut count = 0i64;
        let mut previous = None;
        let mut entered = None;
        let mut intervals = Vec::new();
        let desired = args
            .get(1)
            .and_then(|(_, e)| atom(e))
            .unwrap_or("")
            .trim_matches(['\'', '"']);
        let next = args
            .get(2)
            .and_then(|(_, e)| atom(e))
            .unwrap_or("")
            .trim_matches(['\'', '"']);
        for times in times.windows(2) {
            *cost = cost.checked_sub(1).ok_or(Error::Cost)?;
            let v = if matches!(name, "time_weighted_mean" | "integral") {
                evaluate(first, view, pack, times[0], cost)?
            } else {
                view.value(input, times[0])
            };
            q = quality(q, v.quality);
            if !v.complete() {
                return Ok(Evaluated::unknown());
            }
            let seconds = (times[1] - times[0]) as f64 / 1000.0;
            if matches!(name, "time_weighted_mean" | "integral") {
                let Some((n, u)) = number(&v.value) else {
                    return Ok(Evaluated::unknown());
                };
                unit = u.into();
                total += n * seconds;
            } else {
                let state = view.state_at(input, &v.value, times[0]);
                let state = state.as_deref();
                if state.is_none() {
                    return Ok(Evaluated::unknown());
                }
                if state == Some(desired) {
                    total += seconds;
                    if previous.as_deref() != Some(desired) {
                        if name != "transitions" {
                            count += 1;
                        }
                        if let Some(last) = entered {
                            intervals.push((times[0] - last) as f64 / 1000.0);
                        }
                        entered = Some(times[0]);
                    }
                }
                if name == "transitions"
                    && previous.as_deref() == Some(desired)
                    && state == Some(next)
                {
                    count += 1;
                }
                previous = state.map(str::to_owned);
            }
        }
        let value = match name {
            "integral" => product_unit(pack, &unit, "s", false)
                .map(|(unit, factor)| finite(total * factor, &unit))
                .unwrap_or(Value::Unknown),
            "time_weighted_mean" => finite(total / ((end - start) as f64 / 1000.0), &unit),
            "time_in" => finite(total, "s"),
            "mean_time_in" => finite(total / count as f64, "s"),
            "mean_time_between" => {
                finite(intervals.iter().sum::<f64>() / intervals.len() as f64, "s")
            }
            _ => Value::Integer(count, String::new()),
        };
        return Ok(Evaluated { value, quality: q });
    }
    if name == "count" {
        return Ok(Evaluated {
            value: i64::try_from(samples.len())
                .map(|v| Value::Integer(v, String::new()))
                .unwrap_or(Value::Unknown),
            quality: q,
        });
    }
    if name == "sum" && samples.is_empty() {
        return Ok(Evaluated::good(Value::Integer(0, String::new())));
    }
    if samples.is_empty() {
        return Ok(Evaluated::unknown());
    }
    if matches!(
        name,
        "first" | "last" | "previous" | "delta" | "rate" | "rate_of_change"
    ) {
        samples.sort_by_key(|s| (s.at, s.order));
    }
    if matches!(name, "first" | "last" | "previous") {
        return Ok(match name {
            "first" => samples.first(),
            "last" => samples.last(),
            _ => samples.iter().rev().nth(1),
        }
        .map(|s| s.value.clone())
        .unwrap_or_else(Evaluated::unknown));
    }
    let values = samples
        .iter()
        .map(|s| number(&s.value.value).map(|(v, _)| v))
        .collect::<Option<Vec<_>>>();
    let Some(values) = values else {
        return Ok(Evaluated::unknown());
    };
    let unit = number(&samples[0].value.value)
        .map(|(_, u)| u)
        .unwrap_or("");
    let integers = samples
        .iter()
        .map(|s| {
            if let Value::Integer(v, _) = s.value.value {
                Some(v)
            } else {
                None
            }
        })
        .collect::<Option<Vec<_>>>();
    if let Some(integers) = integers {
        let exact = match name {
            "sum" => Some(integers.iter().try_fold(0i64, |a, b| a.checked_add(*b))),
            "min" => Some(integers.iter().min().copied()),
            "max" => Some(integers.iter().max().copied()),
            "range" => Some(
                integers
                    .iter()
                    .max()
                    .zip(integers.iter().min())
                    .and_then(|(a, b)| a.checked_sub(*b)),
            ),
            "delta" | "rate" => {
                if let Some((Value::Integer(maximum, _), Value::Integer(threshold, _))) =
                    view.counter(input)
                {
                    Some(integers.windows(2).try_fold(0i64, |total, p| {
                        let difference = p[1].checked_sub(p[0])?;
                        let delta = if difference >= 0 {
                            difference
                        } else if p[0] >= maximum.checked_sub(threshold)? && p[1] <= threshold {
                            maximum.checked_sub(p[0])?.checked_add(p[1])?
                        } else if difference.checked_neg()? > threshold && p[1] <= threshold {
                            p[1]
                        } else {
                            return None;
                        };
                        total.checked_add(delta)
                    }))
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(exact) = exact {
            return Ok(Evaluated {
                value: exact
                    .map(|n| {
                        if name == "rate" {
                            product_unit(pack, unit, "s", true)
                                .map(|(unit, factor)| {
                                    finite(
                                        n as f64 / ((end - start) as f64 / 1000.0) * factor,
                                        &unit,
                                    )
                                })
                                .unwrap_or(Value::Unknown)
                        } else {
                            Value::Integer(n, unit.into())
                        }
                    })
                    .unwrap_or(Value::Unknown),
                quality: q,
            });
        }
    }
    let sum = values.iter().fold(0.0, |sum, v| sum + v);
    let mean = sum / values.len() as f64;
    let result = match name {
        "sum" => sum,
        "mean" => mean,
        "min" => values.iter().copied().fold(f64::INFINITY, f64::min),
        "max" => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        "range" => {
            values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                - values.iter().copied().fold(f64::INFINITY, f64::min)
        }
        "stddev" => (values
            .iter()
            .fold(0.0, |sum, v| sum + (v - mean) * (v - mean))
            / values.len() as f64)
            .sqrt(),
        "percentile" => {
            let p = if let Some((_, e)) = args.get(2) {
                evaluate(e, view, pack, at, cost)?
            } else {
                return Ok(Evaluated::unknown());
            };
            let Some((p, _)) = number(&p.value) else {
                return Ok(Evaluated::unknown());
            };
            if !(0.0..=100.0).contains(&p) {
                return Ok(Evaluated::unknown());
            }
            let mut sorted = values.clone();
            sorted.sort_by(f64::total_cmp);
            let index = p / 100.0 * (sorted.len() - 1) as f64;
            let lower = index.floor() as usize;
            let upper = index.ceil() as usize;
            sorted[lower] + (sorted[upper] - sorted[lower]) * (index - lower as f64)
        }
        "delta" | "rate" => {
            let Some((maximum, threshold)) = view.counter(input) else {
                return Ok(Evaluated::unknown());
            };
            let (Some((maximum, _)), Some((threshold, _))) = (number(&maximum), number(&threshold))
            else {
                return Ok(Evaluated::unknown());
            };
            let mut delta = 0.0;
            for pair in values.windows(2) {
                let d = pair[1] - pair[0];
                if d >= 0.0 {
                    delta += d;
                } else if pair[0] >= maximum - threshold && pair[1] <= threshold {
                    delta += maximum - pair[0] + pair[1];
                } else if -d > threshold && pair[1] <= threshold {
                    delta += pair[1];
                } else {
                    return Ok(Evaluated::unknown());
                }
            }
            if name == "rate" {
                delta / ((end - start) as f64 / 1000.0)
            } else {
                delta
            }
        }
        "rate_of_change" => {
            (values[values.len() - 1] - values[0])
                / ((samples[samples.len() - 1].at - samples[0].at) as f64 / 1000.0)
        }
        "flatline" => {
            let band = if let Some((_, e)) = args.get(2) {
                evaluate(e, view, pack, at, cost)?
            } else {
                return Ok(Evaluated::unknown());
            };
            let range = values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                - values.iter().copied().fold(f64::INFINITY, f64::min);
            return Ok(binary(
                "<=",
                Evaluated {
                    value: finite(range, unit),
                    quality: q,
                },
                band,
                pack,
            ));
        }
        _ => return Ok(Evaluated::unknown()),
    };
    Ok(Evaluated {
        value: if matches!(name, "rate" | "rate_of_change") {
            product_unit(pack, unit, "s", true)
                .map(|(unit, factor)| finite(result * factor, &unit))
                .unwrap_or(Value::Unknown)
        } else {
            finite(result, unit)
        },
        quality: q,
    })
}

/// Every atom an expression names (literals included), in reading order.
pub fn references<'a>(expression: &'a Expression, names: &mut Vec<&'a str>) {
    match expression {
        Expression::Atom(n) => names.push(n),
        Expression::Unary(_, e) => references(e, names),
        Expression::Binary(_, a, b) => {
            references(a, names);
            references(b, names);
        }
        Expression::Call(_, args) => {
            for (_, e) in args {
                references(e, names)
            }
        }
    }
}
struct OrderedView<'a> {
    view: &'a dyn View,
    order: u64,
}
impl View for OrderedView<'_> {
    fn history_start(&self) -> Option<i64> {
        self.view.history_start()
    }
    fn value(&self, name: &str, at: i64) -> Evaluated {
        self.view.ordered_value(name, at, self.order)
    }
    fn samples(&self, name: &str, start: i64, end: i64) -> Vec<Sample> {
        self.view
            .samples(name, start, end)
            .into_iter()
            .filter(|s| s.order <= self.order)
            .collect()
    }
    fn boundaries(&self, start: i64, end: i64) -> Vec<i64> {
        self.view.boundaries(start, end)
    }
    fn window(&self, name: &str, at: i64) -> Option<(i64, i64)> {
        self.view.window(name, at)
    }
    fn counter(&self, name: &str) -> Option<(Value, Value)> {
        self.view.counter(name)
    }
    fn state(&self, name: &str, value: &Value) -> Option<String> {
        self.view.state(name, value)
    }
    fn state_at(&self, name: &str, value: &Value, at: i64) -> Option<String> {
        self.view.state_at(name, value, at)
    }
}
