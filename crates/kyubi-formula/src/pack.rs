//! Formula packs: every KPI is data. A pack names its inputs (a unit, or a list of states), its
//! formulas (a unit, a window and an expression in the rules' bounded expression language) and
//! any units it needs beyond the catalogue. Loading checks every expression against its names
//! and units, refuses a cycle, and orders the formulas so each comes after what it reads.
use crate::settings::Settings;
use kyubi_rules_engine::evaluate::{Type, check, duration, references};
use kyubi_rules_lang::expression::{Expression, parse};
use kyubi_rules_lang::pack::{Pack as Units, Unit};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The name of a formula's own window inside its expression (`time_in(x, 'on', window)`).
pub const WINDOW: &str = "window";
/// The length of a formula's own window, in seconds.
pub const WINDOW_LENGTH: &str = "window_length";
/// The set an expression aggregates over members with (`mean(over: things, of: x)`).
pub const MEMBERS: &str = "things";

/// A pack refused at load, nothing of it used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{file}: {reason}")]
pub struct Refused {
    /// The pack file (or `settings`).
    pub file: String,
    /// Why, in plain words.
    pub reason: String,
}

fn refused(file: &str, reason: impl Into<String>) -> Refused {
    Refused {
        file: file.into(),
        reason: reason.into(),
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    edition: String,
    #[serde(default)]
    units: BTreeMap<String, Unit>,
    #[serde(default)]
    inputs: BTreeMap<String, InputFile>,
    #[serde(default, rename = "formula")]
    formulas: Vec<FormulaFile>,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InputFile {
    #[serde(default)]
    title: String,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    states: BTreeMap<String, String>,
    #[serde(default)]
    hold: Option<String>,
    #[serde(default)]
    counter: Option<Counter>,
}

/// A counting-up input: where it rolls over and how low a reset lands, in its unit.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counter {
    /// The highest value before it starts again from zero.
    pub maximum: f64,
    /// A drop to at most this value is a reset, not a fault.
    pub reset: f64,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FormulaFile {
    id: String,
    title: String,
    unit: String,
    window: String,
    #[serde(default)]
    offset: Option<String>,
    expression: String,
}

/// What an input is: a number in a unit (empty: a plain count or ratio), or a state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputKind {
    /// A number; its readings take this unit.
    Number(String),
    /// A state: raw value (as written, `1`, `true`, `RUN`) to state name.
    State(BTreeMap<String, String>),
}

/// One input any formula may read; an instance binds it to a channel, a fixed value or a
/// business record's field.
#[derive(Debug, Clone, PartialEq)]
pub struct Input {
    /// Its name in expressions.
    pub name: String,
    /// What it reads as.
    pub kind: InputKind,
    /// How long one reading holds its value, in milliseconds.
    pub hold_ms: i64,
    /// For a counting-up input (what `delta` and `rate` read).
    pub counter: Option<Counter>,
}

/// One checked formula.
#[derive(Debug, Clone)]
pub struct Formula {
    /// Its name in expressions and results.
    pub id: String,
    /// The pack edition it came from.
    pub edition: String,
    /// What it is, in plain words.
    pub title: String,
    /// The unit its results are sealed in.
    pub unit: String,
    /// Window length.
    pub window_ms: i64,
    /// Windows start at this offset from midnight UTC of 1970 (a shift starting at 06:00 UTC).
    pub offset_ms: i64,
    /// The expression as written.
    pub expression: String,
    pub(crate) tree: Expression,
    /// Inputs it reads itself.
    pub reads: Vec<String>,
    /// Formulas it reads (for the same instance, or its members' through `over: things`).
    pub uses: Vec<String>,
    /// Whether it aggregates over the instance's members.
    pub over_members: bool,
    /// Digest of what decides its results: id, unit, window, offset, expression and the
    /// inputs it reads; a changed formula has a changed digest.
    pub digest: kyubi_core::Hash32,
}

impl Formula {
    /// Start of the window holding `at`.
    pub fn window_start(&self, at: i64) -> i64 {
        let from = at.saturating_sub(self.offset_ms);
        from.div_euclid(self.window_ms)
            .saturating_mul(self.window_ms)
            .saturating_add(self.offset_ms)
    }
}

/// Every pack, checked: units, inputs and formulas in dependency order.
#[derive(Debug, Clone)]
pub struct Catalogue {
    pub(crate) units: Units,
    inputs: BTreeMap<String, Input>,
    formulas: Vec<Formula>,
    index: BTreeMap<String, usize>,
}

impl Catalogue {
    /// Read and check every `*.toml` in `dir`, in name order. An empty folder is an empty
    /// catalogue.
    ///
    /// # Errors
    /// A file that cannot be read within `pack_bytes`, or any refusal of [`Catalogue::load`].
    pub fn load_dir(dir: &Path, base: &Units, settings: &Settings) -> Result<Self, Refused> {
        let shown = dir.display().to_string();
        let entries = std::fs::read_dir(dir).map_err(|e| refused(&shown, e.to_string()))?;
        let mut paths = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "toml"))
            .collect::<Vec<_>>();
        paths.sort();
        if paths.len() > settings.max_packs {
            return Err(refused(
                &shown,
                format!("more than {} packs", settings.max_packs),
            ));
        }
        let limit = std::num::NonZeroUsize::new(settings.pack_bytes)
            .ok_or_else(|| refused("settings", "pack_bytes must be at least 1"))?;
        let mut texts = Vec::new();
        for path in paths {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let bytes =
                kyubi_fs::read_bounded(&path, limit).map_err(|e| refused(&name, e.to_string()))?;
            let text = String::from_utf8(bytes).map_err(|_| refused(&name, "not UTF-8"))?;
            texts.push((name, text));
        }
        Self::load(&texts, base, settings)
    }

    /// Check packs given as (file name, text) over the base unit catalogue.
    ///
    /// # Errors
    /// The first refusal: bad settings, an oversized or malformed pack, a name used twice, an
    /// expression that does not parse or check (unknown name, unit mismatch, wrong function), a
    /// formula that is not a number in its unit, a window mismatch, or a cycle.
    pub fn load(
        texts: &[(String, String)],
        base: &Units,
        settings: &Settings,
    ) -> Result<Self, Refused> {
        settings.check().map_err(|r| refused("settings", r))?;
        let mut units = base.clone();
        let mut inputs: BTreeMap<String, (InputFile, String)> = BTreeMap::new();
        let mut files = Vec::new();
        for (name, text) in texts {
            if text.len() > settings.pack_bytes {
                return Err(refused(
                    name,
                    format!("larger than {} bytes", settings.pack_bytes),
                ));
            }
            let file: File = toml::from_str(text).map_err(|e| refused(name, e.message()))?;
            if file.edition.trim().is_empty() {
                return Err(refused(name, "a pack names its edition"));
            }
            for (code, unit) in &file.units {
                if units.units.insert(code.clone(), unit.clone()).is_some() {
                    return Err(refused(
                        name,
                        format!("unit {code} is already in the catalogue"),
                    ));
                }
            }
            for (input, definition) in &file.inputs {
                good_name(input, settings).map_err(|r| refused(name, r))?;
                match inputs.get(input) {
                    Some((same, _)) if same == definition => {}
                    Some((_, other)) => {
                        return Err(refused(
                            name,
                            format!("input {input} is defined differently in {other}"),
                        ));
                    }
                    None => {
                        inputs.insert(input.clone(), (definition.clone(), name.clone()));
                    }
                }
            }
            files.push((name.clone(), file));
        }
        units
            .validate()
            .map_err(|e| refused("units", e.to_string()))?;
        if inputs.len() > settings.max_inputs {
            return Err(refused(
                "packs",
                format!("more than {} inputs", settings.max_inputs),
            ));
        }
        let mut checked_inputs = BTreeMap::new();
        for (input, (definition, file)) in &inputs {
            checked_inputs.insert(
                input.clone(),
                self::input(input, definition, &units, settings).map_err(|r| refused(file, r))?,
            );
        }
        let mut declared: BTreeMap<String, (String, Type, String)> = BTreeMap::new();
        let count: usize = files.iter().map(|(_, f)| f.formulas.len()).sum();
        if count > settings.max_formulas {
            return Err(refused(
                "packs",
                format!("more than {} formulas", settings.max_formulas),
            ));
        }
        for (file, pack) in &files {
            for formula in &pack.formulas {
                good_name(&formula.id, settings).map_err(|r| refused(file, r))?;
                if checked_inputs.contains_key(&formula.id) {
                    return Err(refused(
                        file,
                        format!("{} is both an input and a formula", formula.id),
                    ));
                }
                units
                    .resolve(&formula.unit)
                    .map_err(|e| refused(file, format!("{}: {e}", formula.id)))?;
                let unit = Type::Number(formula.unit.clone());
                if declared
                    .insert(
                        formula.id.clone(),
                        (file.clone(), unit, pack.edition.clone()),
                    )
                    .is_some()
                {
                    return Err(refused(
                        file,
                        format!("formula {} is defined twice", formula.id),
                    ));
                }
            }
        }
        let mut names: BTreeMap<String, Type> = checked_inputs
            .values()
            .map(|i: &Input| {
                (
                    i.name.clone(),
                    match &i.kind {
                        InputKind::Number(unit) => Type::Number(unit.clone()),
                        InputKind::State(_) => Type::Text,
                    },
                )
            })
            .collect();
        names.extend(
            declared
                .iter()
                .map(|(id, (_, ty, _))| (id.clone(), ty.clone())),
        );
        names.insert(WINDOW.into(), Type::Window);
        let seconds = units
            .resolve("s")
            .map_err(|_| refused("units", "the catalogue has no unit s (seconds)"))?
            .0
            .to_owned();
        names.insert(WINDOW_LENGTH.into(), Type::Number(seconds));
        let mut formulas = Vec::new();
        for (file, pack) in &files {
            for f in &pack.formulas {
                formulas.push(
                    formula(f, &pack.edition, &names, &checked_inputs, &units, settings)
                        .map_err(|r| refused(file, format!("{}: {r}", f.id)))?,
                );
            }
        }
        let formulas = ordered(formulas)?;
        let index = formulas
            .iter()
            .enumerate()
            .map(|(i, f)| (f.id.clone(), i))
            .collect();
        Ok(Self {
            units,
            inputs: checked_inputs,
            formulas,
            index,
        })
    }

    /// Formulas in dependency order: each after every formula it reads.
    pub fn formulas(&self) -> &[Formula] {
        &self.formulas
    }

    /// A formula by name.
    pub fn formula(&self, id: &str) -> Option<&Formula> {
        self.index.get(id).map(|i| &self.formulas[*i])
    }

    pub(crate) fn position(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    /// An input by name.
    pub fn input(&self, name: &str) -> Option<&Input> {
        self.inputs.get(name)
    }

    /// Check a schema's computed fields, given as (field id, formula): each names a formula a
    /// pack defines.
    ///
    /// # Errors
    /// The first field naming a formula no pack defines.
    pub fn check_computed<'a>(
        &self,
        fields: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<(), Refused> {
        for (field, formula) in fields {
            if self.formula(formula).is_none() {
                return Err(refused(
                    field,
                    format!("computes {formula}, which no formula pack defines"),
                ));
            }
        }
        Ok(())
    }

    /// The unit catalogue the formulas were checked against.
    pub fn units(&self) -> &Units {
        &self.units
    }
}

fn good_name(name: &str, settings: &Settings) -> Result<(), String> {
    let mut chars = name.chars();
    let first = chars.next().is_some_and(|c| c.is_ascii_lowercase());
    if !first
        || name.chars().count() > settings.name_chars
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(format!(
            "{name:?}: a name is a lower-case letter, then letters, digits or _, at most {} long",
            settings.name_chars
        ));
    }
    if matches!(name, WINDOW | WINDOW_LENGTH | MEMBERS) || reserved(name) {
        return Err(format!("{name} is a word of the expression language"));
    }
    Ok(())
}

fn reserved(name: &str) -> bool {
    matches!(
        name,
        "true" | "false" | "unknown" | "and" | "or" | "xor" | "not" | "over" | "of"
    )
}

fn input(
    name: &str,
    file: &InputFile,
    units: &Units,
    settings: &Settings,
) -> Result<Input, String> {
    if file.title.chars().count() > settings.title_chars {
        return Err(format!(
            "{name}: title longer than {}",
            settings.title_chars
        ));
    }
    let hold_ms = match &file.hold {
        Some(text) => duration(text).map_err(|e| format!("{name}: hold {e}"))?,
        None => settings.hold_ms,
    };
    let kind = match (&file.unit, file.states.is_empty()) {
        (Some(_), false) => return Err(format!("{name}: an input has a unit or states, not both")),
        (Some(unit), true) => {
            if !unit.is_empty() {
                units.resolve(unit).map_err(|e| format!("{name}: {e}"))?;
            }
            InputKind::Number(unit.clone())
        }
        (None, true) => InputKind::Number(String::new()),
        (None, false) => {
            if file
                .states
                .iter()
                .any(|(raw, state)| raw.is_empty() || state.is_empty())
            {
                return Err(format!("{name}: a state and its raw value are named"));
            }
            InputKind::State(file.states.clone())
        }
    };
    if let Some(c) = file.counter
        && !(c.maximum.is_finite() && c.reset.is_finite() && c.reset >= 0.0 && c.maximum > c.reset)
    {
        return Err(format!(
            "{name}: a counter's maximum is above its reset, both finite"
        ));
    }
    if file.counter.is_some() && !matches!(kind, InputKind::Number(_)) {
        return Err(format!("{name}: only a number input counts"));
    }
    Ok(Input {
        name: name.into(),
        kind,
        hold_ms,
        counter: file.counter,
    })
}

fn formula(
    file: &FormulaFile,
    edition: &str,
    names: &BTreeMap<String, Type>,
    inputs: &BTreeMap<String, Input>,
    units: &Units,
    settings: &Settings,
) -> Result<Formula, String> {
    if file.title.trim().is_empty() || file.title.chars().count() > settings.title_chars {
        return Err(format!(
            "a title of 1 to {} characters",
            settings.title_chars
        ));
    }
    let window_ms = duration(&file.window).map_err(|e| format!("window {e}"))?;
    if window_ms <= 0 {
        return Err("a window is longer than nothing".into());
    }
    let offset_ms = match &file.offset {
        Some(text) => duration(text).map_err(|e| format!("offset {e}"))?,
        None => 0,
    };
    if offset_ms >= window_ms {
        return Err("the offset is shorter than the window".into());
    }
    let tree = parse(
        &file.expression,
        settings.expression_bytes,
        settings.expression_depth,
    )
    .map_err(|e| e.to_string())?;
    let mut cost = settings.check_cost;
    let ty = check(&tree, names, units, &mut cost).map_err(|e| e.to_string())?;
    let Type::Number(found) = ty else {
        return Err("a formula gives a number".into());
    };
    let found = if found.is_empty() {
        "1".to_owned()
    } else {
        found
    };
    units
        .convert(1.0, &found, &file.unit)
        .map_err(|_| format!("gives {found}, which does not convert to {}", file.unit))?;
    let mut atoms = Vec::new();
    references(&tree, &mut atoms);
    let mut reads = BTreeSet::new();
    let mut uses = BTreeSet::new();
    for atom in atoms {
        if inputs.contains_key(atom) {
            reads.insert(atom.to_owned());
        } else if names.contains_key(atom) && !matches!(atom, WINDOW | WINDOW_LENGTH) {
            uses.insert(atom.to_owned());
        }
    }
    if let Some(input) = uncounted(&tree, inputs) {
        return Err(format!(
            "delta and rate read a counter: give {input} its counter (maximum, reset)"
        ));
    }
    if uses.contains(&file.id) {
        return Err("a formula cannot read itself".into());
    }
    if let Some(averaged) = averaged_ratio(&tree, names, units, settings) {
        return Err(format!(
            "averages {averaged}, a ratio, over members; a roll-up is computed from parts: sum each part over the members and divide (sum(over: things, of: part) / sum(over: things, of: whole))"
        ));
    }
    let over_members = calls_over_members(&tree);
    let mut enc = kyubi_core::Encoder::new(b"kyubi/formula/v1\0");
    enc.text(&file.id)
        .text(&file.unit)
        .i64(window_ms)
        .i64(offset_ms)
        .text(&file.expression);
    for name in &reads {
        let input = &inputs[name];
        enc.text(name).i64(input.hold_ms);
        if let Some(c) = input.counter {
            enc.u64(c.maximum.to_bits()).u64(c.reset.to_bits());
        }
        match &input.kind {
            InputKind::Number(unit) => {
                enc.u8(0).text(unit);
            }
            InputKind::State(states) => {
                enc.u8(1)
                    .u32(u32::try_from(states.len()).unwrap_or(u32::MAX));
                for (raw, state) in states {
                    enc.text(raw).text(state);
                }
            }
        }
    }
    Ok(Formula {
        id: file.id.clone(),
        edition: edition.into(),
        title: file.title.clone(),
        unit: file.unit.clone(),
        window_ms,
        offset_ms,
        expression: file.expression.clone(),
        tree,
        reads: reads.into_iter().collect(),
        uses: uses.into_iter().collect(),
        over_members,
        digest: enc.finish(),
    })
}

/// An input read by `delta` or `rate` that does not declare its counter.
fn uncounted<'a>(tree: &'a Expression, inputs: &BTreeMap<String, Input>) -> Option<&'a str> {
    match tree {
        Expression::Atom(_) => None,
        Expression::Unary(_, a) => uncounted(a, inputs),
        Expression::Binary(_, a, b) => uncounted(a, inputs).or_else(|| uncounted(b, inputs)),
        Expression::Call(name, args) => {
            if matches!(name.as_str(), "delta" | "rate")
                && let Some((_, Expression::Atom(first))) = args.first()
                && inputs.get(first).is_some_and(|i| i.counter.is_none())
            {
                return Some(first);
            }
            args.iter().find_map(|(_, e)| uncounted(e, inputs))
        }
    }
}

/// The `of` of a `mean(over: things, of: x)` whose `x` is a ratio (no unit, or one that
/// converts to `1`): a mean of percentages is not the figure of the whole.
fn averaged_ratio(
    tree: &Expression,
    names: &BTreeMap<String, Type>,
    units: &Units,
    settings: &Settings,
) -> Option<String> {
    match tree {
        Expression::Atom(_) => None,
        Expression::Unary(_, a) => averaged_ratio(a, names, units, settings),
        Expression::Binary(_, a, b) => averaged_ratio(a, names, units, settings)
            .or_else(|| averaged_ratio(b, names, units, settings)),
        Expression::Call(name, args) => {
            if name == "mean"
                && args.iter().any(|(n, _)| n.as_deref() == Some("over"))
                && let Some((_, of)) = args.iter().find(|(n, _)| n.as_deref() == Some("of"))
            {
                let mut cost = settings.check_cost;
                if let Ok(Type::Number(unit)) = check(of, names, units, &mut cost)
                    && (unit.is_empty() || units.convert(1.0, &unit, "1").is_ok())
                {
                    return Some(written_of(of));
                }
            }
            args.iter()
                .find_map(|(_, e)| averaged_ratio(e, names, units, settings))
        }
    }
}

fn written_of(tree: &Expression) -> String {
    match tree {
        Expression::Atom(name) => name.clone(),
        _ => "an expression".into(),
    }
}

fn calls_over_members(tree: &Expression) -> bool {
    match tree {
        Expression::Atom(_) => false,
        Expression::Unary(_, a) => calls_over_members(a),
        Expression::Binary(_, a, b) => calls_over_members(a) || calls_over_members(b),
        Expression::Call(_, args) => args
            .iter()
            .any(|(name, e)| name.as_deref() == Some("over") || calls_over_members(e)),
    }
}

/// Dependency order; formulas that read one another share a window.
fn ordered(formulas: Vec<Formula>) -> Result<Vec<Formula>, Refused> {
    let by_id: BTreeMap<&str, &Formula> = formulas.iter().map(|f| (f.id.as_str(), f)).collect();
    for f in &formulas {
        for used in &f.uses {
            let other = by_id[used.as_str()];
            if (other.window_ms, other.offset_ms) != (f.window_ms, f.offset_ms) {
                return Err(refused(
                    &f.id,
                    format!(
                        "reads {used}, which has another window; formulas read one another within the same window"
                    ),
                ));
            }
        }
    }
    let mut placed: BTreeSet<String> = BTreeSet::new();
    let mut order = Vec::new();
    let mut left: Vec<Formula> = formulas;
    while !left.is_empty() {
        let (ready, waiting): (Vec<Formula>, Vec<Formula>) = left
            .into_iter()
            .partition(|f| f.uses.iter().all(|u| placed.contains(u)));
        if ready.is_empty() {
            let names = waiting.iter().map(|f| f.id.as_str()).collect::<Vec<_>>();
            return Err(refused(
                "packs",
                format!(
                    "formulas read one another in a circle: {}",
                    names.join(", ")
                ),
            ));
        }
        for f in ready {
            placed.insert(f.id.clone());
            order.push(f);
        }
        left = waiting;
    }
    Ok(order)
}
