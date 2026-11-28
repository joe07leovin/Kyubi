//! Strict, bounded proposals with stable canonical YAML and reversible text rendering.
use crate::pack::Pack;
use serde_json::Value;

/// Caller-owned admission budgets; a parser never grows a persistent queue.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Maximum UTF-8 document bytes.
    pub bytes: usize,
    /// Maximum structural depth (flow brackets and block indentation).
    pub depth: usize,
}
/// Document family and published schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Semantic rule proposal.
    Rule,
    /// Site binding proposal.
    Binding,
    /// Effective-dated site settings proposal.
    Settings,
}
impl Kind {
    /// Frozen JSON Schema, including shaped but unavailable reserved keys.
    pub fn schema(self) -> &'static str {
        match self {
            Self::Rule => include_str!("../schemas/rule-v1.json"),
            Self::Binding => include_str!("../schemas/binding-v1.json"),
            Self::Settings => include_str!("../schemas/settings-v1.json"),
        }
    }
}
/// Exact refusal cause; parser sources remain available to callers.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Document syntax failed.
    #[error("invalid YAML: {0}")]
    Yaml(#[from] serde_saphyr::Error),
    /// Text view or built-in schema syntax failed.
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// Reserved language feature with its path.
    #[error("{0}: not in this version")]
    NotInThisVersion(String),
    /// Integer schema fields require an integer representation.
    #[error("{0}: integer field accepts integer text only")]
    IntegerText(String),
    /// Malformed statement view.
    #[error("expected keyword and JSON value")]
    Statement,
    /// Duplicate or reserved statement name.
    #[error("duplicate or reserved statement: {0}")]
    Duplicate(String),
    /// Value rules cannot emit actions.
    #[error("actions on a value rule are refused")]
    ValueActions,
    /// Actions of one rule must share their timing mode.
    #[error("actions mix early and final")]
    MixedActions,
    /// Admission byte bound exceeded.
    #[error("document byte budget exceeded")]
    Bytes,
    /// Admission structural bound exceeded.
    #[error("document nesting budget exceeded")]
    Depth,
    /// YAML graph/typed nodes are outside this language.
    #[error("YAML anchors, aliases and tags are refused")]
    YamlFeature,
    /// The YAML event parser's original cause.
    #[error(transparent)]
    Events(#[from] serde_saphyr::granit_parser::ScanError),
    /// Schema failure with its complete original validation cause.
    #[error("{path}: {source}")]
    Schema {
        /// Field path in the proposal.
        path: String,
        /// Owned JSON Schema validation failure.
        #[source]
        source: Box<jsonschema::ValidationError<'static>>,
    },
    /// Unit catalogue refusal.
    #[error(transparent)]
    Unit(#[from] crate::pack::Error),
    /// Exact syntax refusal retained as a source.
    #[error(transparent)]
    Expression(#[from] crate::expression::Error),
    /// Named quantity refusal retaining its catalogue cause.
    #[error("{name}: {source}")]
    Literal {
        /// Binding or setting name.
        name: String,
        /// Underlying unit or quantity refusal.
        #[source]
        source: Box<crate::pack::Error>,
    },
}
/// A schema-checked proposal; it grants no execution or signing authority.
#[derive(Debug, Clone)]
pub struct Document {
    kind: Kind,
    value: Value,
}
impl Document {
    /// Parse one strict YAML document and check all available contracts.
    /// # Errors
    /// Refuses budgets, YAML aliases/tags/merges/duplicates, shape errors and unavailable keys.
    pub fn parse(kind: Kind, text: &str, limits: Limits, pack: &Pack) -> Result<Self, Error> {
        let value = parse_value(text, limits)?;
        Self::checked(kind, value, pack, limits)
    }
    /// Check strict JSON with the same contracts and duplicate-key refusal as YAML.
    ///
    /// # Errors
    /// Refuses invalid JSON, admission budgets and all document contract failures.
    pub fn from_json(kind: Kind, text: &str, limits: Limits, pack: &Pack) -> Result<Self, Error> {
        if text.len() > limits.bytes {
            return Err(Error::Bytes);
        }
        let _: Value = serde_json::from_str(text)?;
        Self::parse(kind, text, limits, pack)
    }

    /// Schema-checked semantic fields, for the bounded evaluator.
    pub fn value(&self) -> &Value {
        &self.value
    }

    fn checked(kind: Kind, mut value: Value, pack: &Pack, limits: Limits) -> Result<Self, Error> {
        let ordered: crate::canonical::Schema = serde_json::from_str(kind.schema())?;
        ordered.integers(&value, "")?;
        let schema: Value = serde_json::from_str(kind.schema())?;
        let validator = jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .map_err(|e| Error::Schema {
                path: "schema".into(),
                source: Box::new(e.to_owned()),
            })?;
        if let Err(e) = validator.validate(&value) {
            return Err(Error::Schema {
                path: e.instance_path().to_string(),
                source: Box::new(e.to_owned()),
            });
        }
        match kind {
            Kind::Rule => check_rule(&value, pack, limits)?,
            Kind::Binding => {
                if let Some(values) = value["binding"].as_object() {
                    for (name, v) in values {
                        check_literal(name, v, pack)?;
                    }
                }
            }
            Kind::Settings => {
                if let Some(values) = value.as_object() {
                    for (name, v) in values {
                        if name != "schema" {
                            check_literal(name, &v["value"], pack)?;
                        }
                    }
                }
            }
        }
        // Omit only specified defaults, never invent absent keys.
        if kind == Kind::Rule {
            if let Some(inputs) = value.get_mut("inputs").and_then(Value::as_object_mut) {
                for input in inputs.values_mut() {
                    if input["sort"] == "reading" {
                        input.as_object_mut().map(|m| m.remove("sort"));
                    }
                }
            }
            if let Some(actions) = value.get_mut("actions").and_then(Value::as_array_mut) {
                for action in actions {
                    if action["act"] == "final" {
                        action.as_object_mut().map(|m| m.remove("act"));
                    }
                }
            }
        }
        normalize(kind, &mut value, pack)?;
        prune(&mut value);
        // Empty optional containers disappear, but never conceal an unknown key
        // (checked above) or leave a required container absent in canonical text.
        if let Err(e) = validator.validate(&value) {
            return Err(Error::Schema {
                path: e.instance_path().to_string(),
                source: Box::new(e.to_owned()),
            });
        }
        Ok(Self { kind, value })
    }
    /// Schema property order at every level; open names sort bytewise explicitly.
    /// Comments, empty containers, absent fields and specified defaults never enter bytes.
    /// # Errors
    /// Propagates a serialization failure with its source.
    pub fn canonical_yaml(&self) -> Result<Vec<u8>, Error> {
        let schema: crate::canonical::Schema = serde_json::from_str(self.kind.schema())?;
        schema.root(&self.value)
    }
    fn keys(&self) -> Result<Vec<&str>, Error> {
        let schema: crate::canonical::Schema = serde_json::from_str(self.kind.schema())?;
        Ok(schema.keys(&self.value))
    }
    /// Reversible statement view. `rule`, `take` and `do` name id, inputs and actions.
    /// # Errors
    /// Propagates JSON serialization errors.
    pub fn text_view(&self) -> Result<String, Error> {
        let mut text = String::new();
        for key in self.keys()? {
            if self.kind == Kind::Settings && key != "schema" {
                text.push_str("setting ");
                text.push_str(&serde_json::to_string(&(key, &self.value[key]))?);
                text.push('\n');
                continue;
            }
            let keyword = match key {
                "id" => "rule",
                "inputs" => "take",
                "actions" => "do",
                _ => key,
            };
            text.push_str(keyword);
            text.push(' ');
            text.push_str(&serde_json::to_string(&self.value[key])?);
            text.push('\n');
        }
        Ok(text)
    }
    /// Parse the statement view through the same schema and checker.
    /// # Errors
    /// Refuses malformed/repeated statements, budgets and the same semantic failures as YAML.
    pub fn from_text(kind: Kind, text: &str, limits: Limits, pack: &Pack) -> Result<Self, Error> {
        if text.len() > limits.bytes {
            return Err(Error::Bytes);
        }
        let mut map = serde_json::Map::new();
        for line in text.lines() {
            let (keyword, encoded) = line.split_once(' ').ok_or_else(|| Error::Statement)?;
            let _: Value = serde_json::from_str(encoded)?;
            let parsed = parse_value(encoded, limits)?;
            if kind == Kind::Settings && keyword == "setting" {
                let (name, value): (String, Value) = serde_json::from_value(parsed)?;
                if name == "schema" || map.insert(name, value).is_some() {
                    return Err(Error::Duplicate("setting".into()));
                }
                continue;
            }
            let key = if kind == Kind::Rule {
                match keyword {
                    "rule" => "id",
                    "take" => "inputs",
                    "do" => "actions",
                    _ => keyword,
                }
            } else {
                keyword
            };
            if map.insert(key.into(), parsed).is_some() {
                return Err(Error::Duplicate(keyword.into()));
            }
        }
        Self::checked(kind, Value::Object(map), pack, limits)
    }
}
fn unavailable(path: &str) -> Error {
    Error::NotInThisVersion(path.into())
}
fn check_rule(value: &Value, pack: &Pack, limits: Limits) -> Result<(), Error> {
    if let Some(cross) = value.get("cross_site") {
        if cross["id"] != value["id"]
            || cross["supply"]["site"] == cross["demand"]["site"]
            || cross["supply"]["unit"] != cross["demand"]["unit"]
        {
            return Err(unavailable("cross_site binding identity, sites or units"));
        }
        return Ok(());
    }
    if value.get("extends").is_some() {
        return Err(unavailable("extends"));
    }
    if value["scope"].get("path").is_some() {
        return Err(unavailable("scope.path"));
    }
    if value["audience"]
        .as_str()
        .is_some_and(|s| s.starts_with("binding."))
    {
        return Err(unavailable("audience from binding"));
    }
    let mut expressions = Vec::new();
    for selector in ["for_each", "across"] {
        if let Some(expr) = value["scope"][selector]["where"].as_str() {
            expressions.push(expr);
        }
    }
    if let Some(bindings) = value.get("let").and_then(Value::as_object) {
        expressions.extend(bindings.values().filter_map(Value::as_str));
    }
    for field in ["condition", "value"] {
        if let Some(expr) = value["result"][field].as_str() {
            expressions.push(expr);
        }
    }
    for expr in expressions {
        crate::expression::parse(expr, limits.bytes, limits.depth)?;
    }
    let result = &value["result"];
    if matches!(result["kind"].as_str(), Some("alarm" | "expectation")) {
        return Err(unavailable("result.kind"));
    }
    for key in ["alarm", "hysteresis", "expect", "within"] {
        if result.get(key).is_some() {
            return Err(unavailable(&format!("result.{key}")));
        }
    }
    if let Some(inputs) = value["inputs"].as_object() {
        for (name, input) in inputs {
            if let Some(counter) = input.get("counter") {
                for field in ["max", "reset_threshold"] {
                    check_literal(
                        &format!("inputs.{name}.counter.{field}"),
                        &counter[field],
                        pack,
                    )?;
                }
            }
            if input["of"].get("lookup").is_some() {
                return Err(unavailable(&format!("inputs.{name}.of.lookup")));
            }
            if let Some(unit) = input["unit"].as_str() {
                pack.resolve(unit)?;
            }
        }
    }
    if let Some(windows) = value.get("windows").and_then(Value::as_object) {
        for (name, window) in windows {
            if !window["ends_at"]
                .as_str()
                .is_some_and(|s| s.starts_with("tick "))
            {
                return Err(unavailable(&format!("windows.{name}.ends_at")));
            }
        }
    }
    if let Some(triggers) = value["when"].as_array() {
        for trigger in triggers {
            for expr in [
                trigger["on_rise"].as_str(),
                trigger["on_fall"].as_str(),
                trigger["hysteresis"]["on"].as_str(),
                trigger["hysteresis"]["off"].as_str(),
            ]
            .into_iter()
            .flatten()
            {
                crate::expression::parse(expr, limits.bytes, limits.depth)?;
            }
            if let Some(bands) = trigger["deadband"].as_object() {
                for (name, band) in bands {
                    check_literal(name, band, pack)?;
                }
            }
            for key in ["sequence", "at"] {
                if trigger.get(key).is_some() {
                    return Err(unavailable(&format!("when.{key}")));
                }
            }
        }
    }
    if let Some(actions) = value.get("actions").and_then(Value::as_array) {
        if !actions.is_empty() && result["kind"] == "value" {
            return Err(Error::ValueActions);
        }
        let mut names = std::collections::BTreeSet::new();
        for action in actions {
            if action.get("escalate").is_some() {
                return Err(unavailable("actions.escalate"));
            }
            if !names.insert(action["name"].as_str()) {
                return Err(Error::Duplicate("action name".into()));
            }
        }
    }
    Ok(())
}
fn check_literal(name: &str, value: &Value, pack: &Pack) -> Result<(), Error> {
    if let Some(s) = value.as_str()
        && s.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+')
    {
        pack.quantity(s).map_err(|source| Error::Literal {
            name: name.into(),
            source: Box::new(source),
        })?;
    }
    Ok(())
}
fn admission(text: &str, limits: Limits) -> Result<(), Error> {
    use serde_saphyr::granit_parser::{Event, Parser};
    if text.len() > limits.bytes {
        return Err(Error::Bytes);
    }
    let mut parser = Parser::new_from_str(text);
    let mut depth = 0usize;
    while let Some(event) = parser.next_event() {
        match event?.0 {
            Event::Alias(_) | Event::UnresolvedAlias(_) | Event::Anchor(_, _) => {
                return Err(Error::YamlFeature);
            }
            Event::Scalar(_, _, anchor, tag) => {
                if anchor != 0 || tag.is_some() {
                    return Err(Error::YamlFeature);
                }
            }
            Event::SequenceStart(_, anchor, tag) | Event::MappingStart(_, anchor, tag) => {
                if anchor != 0 || tag.is_some() {
                    return Err(Error::YamlFeature);
                }
                depth += 1;
                if depth > limits.depth {
                    return Err(Error::Depth);
                }
            }
            Event::SequenceEnd | Event::MappingEnd => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}
fn normalize(kind: Kind, value: &mut Value, pack: &Pack) -> Result<(), Error> {
    fn quantity(value: &mut Value, pack: &Pack) -> Result<(), Error> {
        if let Some(s) = value.as_str()
            && s.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+')
        {
            let text = match pack.quantity(s)? {
                kyubi_rules_contract::rules::Value::Integer(n, unit) => format!("{n} {unit}"),
                kyubi_rules_contract::rules::Value::Quantity(n, unit) => {
                    let number = n.get().to_string();
                    // A whole f64 outside i64 must retain floating syntax so its
                    // canonical text is not re-admitted as an overflowing integer.
                    let number = if !number.contains(['.', 'e']) && number.parse::<i64>().is_err() {
                        format!("{:?}", n.get())
                    } else {
                        number
                    };
                    format!("{number} {unit}")
                }
                _ => return Err(Error::Unit(crate::pack::Error::Literal)),
            };
            *value = Value::String(text);
        }
        Ok(())
    }
    match kind {
        Kind::Binding => {
            if let Some(values) = value["binding"].as_object_mut() {
                for v in values.values_mut() {
                    quantity(v, pack)?;
                }
            }
        }
        Kind::Settings => {
            if let Some(values) = value.as_object_mut() {
                for (key, v) in values {
                    if key != "schema" {
                        quantity(&mut v["value"], pack)?;
                    }
                }
            }
        }
        Kind::Rule => {
            if let Some(triggers) = value.get_mut("when").and_then(Value::as_array_mut) {
                for trigger in triggers {
                    if let Some(bands) = trigger.get_mut("deadband").and_then(Value::as_object_mut)
                    {
                        for band in bands.values_mut() {
                            quantity(band, pack)?;
                        }
                    }
                }
            }
            if let Some(inputs) = value.get_mut("inputs").and_then(Value::as_object_mut) {
                for v in inputs.values_mut() {
                    if let Some(unit) = v["unit"].as_str() {
                        v["unit"] = Value::String(pack.resolve(unit)?.0.into());
                    }
                    if let Some(counter) = v.get_mut("counter") {
                        quantity(&mut counter["max"], pack)?;
                        quantity(&mut counter["reset_threshold"], pack)?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn parse_value(text: &str, limits: Limits) -> Result<Value, Error> {
    admission(text, limits)?;
    let mut options = serde_saphyr::Options::default();
    let mut budget = serde_saphyr::Budget::default();
    budget.max_depth = limits.depth;
    budget.flow_nesting_limit = limits.depth;
    budget.max_events = limits.bytes.saturating_mul(2);
    budget.max_nodes = limits.bytes;
    budget.max_total_scalar_bytes = limits.bytes;
    budget.max_aliases = 0;
    budget.max_anchors = 0;
    budget.max_documents = 1;
    budget.max_merge_keys = 0;
    options.budget = Some(budget);
    options.duplicate_keys = serde_saphyr::DuplicateKeyPolicy::Error;
    options.merge_keys = serde_saphyr::MergeKeyPolicy::Error;
    options.non_finite_float_policy = serde_saphyr::NonFiniteFloatPolicy::Reject;
    let value: Value = serde_saphyr::from_str_with_options(text, options)?;
    Ok(value)
}

fn prune(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for v in map.values_mut() {
                prune(v);
            }
            map.retain(|_, v| {
                !v.as_object().is_some_and(|x| x.is_empty())
                    && !v.as_array().is_some_and(|x| x.is_empty())
            });
        }
        Value::Array(items) => {
            for v in items {
                prune(v);
            }
        }
        _ => {}
    }
}
