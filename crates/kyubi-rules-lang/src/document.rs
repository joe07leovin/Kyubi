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
    /// Schema or semantic refusal with a field path.
    #[error("{0}")]
    Refused(String),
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
        admission(text, limits)?;
        let value = parse_value(text, limits)?;
        Self::checked(kind, value, pack, limits)
    }
    fn checked(kind: Kind, mut value: Value, pack: &Pack, limits: Limits) -> Result<Self, Error> {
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
            if let Some(inputs) = value["inputs"].as_object_mut() {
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
        Ok(Self { kind, value })
    }
    /// Fixed root key order; nested maps sort bytewise. JSON flow values are strict YAML.
    /// Comments, absent fields and specified defaults never enter these bytes.
    /// # Errors
    /// Propagates a serialization failure with its source.
    pub fn canonical_yaml(&self) -> Result<Vec<u8>, Error> {
        let mut out = String::new();
        for key in self.keys() {
            out.push_str(&serde_json::to_string(key)?);
            out.push_str(": ");
            out.push_str(&serde_json::to_string(&self.value[key])?);
            out.push('\n');
        }
        Ok(out.into_bytes())
    }
    fn keys(&self) -> Vec<&str> {
        let order: &[&str] = match self.kind {
            Kind::Rule => &[
                "schema",
                "id",
                "version",
                "about",
                "rationale",
                "owner",
                "audience",
                "scope",
                "inputs",
                "let",
                "windows",
                "when",
                "late_up_to",
                "result",
                "actions",
                "tests",
                "carry_over",
                "extends",
            ],
            Kind::Binding => &["schema", "rule", "site", "version", "binding"],
            Kind::Settings => &["schema"],
        };
        let mut keys: Vec<_> = order
            .iter()
            .copied()
            .filter(|k| self.value.get(k).is_some())
            .collect();
        if let Some(map) = self.value.as_object() {
            keys.extend(
                map.keys()
                    .map(String::as_str)
                    .filter(|k| !order.contains(k)),
            );
        }
        keys
    }
    /// Reversible statement view. `rule`, `take` and `do` name id, inputs and actions.
    /// # Errors
    /// Propagates JSON serialization errors.
    pub fn text_view(&self) -> Result<String, Error> {
        let mut text = String::new();
        for key in self.keys() {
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
        admission(text, limits)?;
        let mut map = serde_json::Map::new();
        for line in text.lines() {
            let (keyword, encoded) = line
                .split_once(' ')
                .ok_or_else(|| Error::Refused("expected keyword and JSON value".into()))?;
            let _: Value = serde_json::from_str(encoded)?;
            let parsed = parse_value(encoded, limits)?;
            if kind == Kind::Settings && keyword == "setting" {
                let (name, value): (String, Value) = serde_json::from_value(parsed)?;
                if name == "schema" || map.insert(name, value).is_some() {
                    return Err(Error::Refused("duplicate or reserved setting name".into()));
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
                return Err(Error::Refused(format!("duplicate statement {keyword}")));
            }
        }
        Self::checked(kind, Value::Object(map), pack, limits)
    }
}
fn unavailable(path: &str) -> Error {
    Error::Refused(format!("{path}: not in this version"))
}
fn check_rule(value: &Value, pack: &Pack, limits: Limits) -> Result<(), Error> {
    for key in ["carry_over", "extends"] {
        if value.get(key).is_some() {
            return Err(unavailable(key));
        }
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
            if input.get("counter").is_some() {
                return Err(unavailable(&format!("inputs.{name}.counter")));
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
            for key in [
                "sequence",
                "hysteresis",
                "deadband",
                "on_rise",
                "on_fall",
                "at",
            ] {
                if trigger.get(key).is_some() {
                    return Err(unavailable(&format!("when.{key}")));
                }
            }
        }
    }
    if let Some(actions) = value.get("actions").and_then(Value::as_array) {
        if !actions.is_empty() && result["kind"] == "value" {
            return Err(Error::Refused("actions on a value rule are refused".into()));
        }
        let mut act = None;
        let mut names = std::collections::BTreeSet::new();
        for action in actions {
            if action.get("escalate").is_some() {
                return Err(unavailable("actions.escalate"));
            }
            if !names.insert(action["name"].as_str()) {
                return Err(Error::Refused("duplicate action name".into()));
            }
            let next = action["act"].as_str().unwrap_or("final");
            if act.is_some_and(|a| a != next) {
                return Err(Error::Refused("actions mix early and final".into()));
            }
            act = Some(next);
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
    if text.len() > limits.bytes {
        return Err(Error::Refused("document byte budget exceeded".into()));
    }
    let mut depth = 0usize;
    let mut quote = None;
    let mut escape = false;
    for line in text.lines() {
        if line.len() - line.trim_start().len() > limits.depth.saturating_mul(2) {
            return Err(Error::Refused("document nesting budget exceeded".into()));
        }
        for c in line.chars() {
            if escape {
                escape = false;
                continue;
            }
            if quote == Some('"') && c == '\\' {
                escape = true;
                continue;
            }
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                }
                continue;
            }
            match c {
                '\'' | '"' => quote = Some(c),
                '#' => break,
                '&' | '*' | '!' => {
                    return Err(Error::Refused(
                        "YAML anchors, aliases and tags are refused".into(),
                    ));
                }
                '[' | '{' => {
                    depth += 1;
                    if depth > limits.depth {
                        return Err(Error::Refused("document nesting budget exceeded".into()));
                    }
                }
                ']' | '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    Ok(())
}

fn parse_value(text: &str, limits: Limits) -> Result<Value, Error> {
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
