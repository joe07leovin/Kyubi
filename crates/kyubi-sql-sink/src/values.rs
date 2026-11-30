//! How values reach the database: as bound parameters, or, only where a profile cannot
//! bind, through the one escaping function its dialect declares. Identifiers never come
//! from values; they are reviewed layout data.
use crate::{Error, profile::SqlPlan};
use serde::Deserialize;
use serde_json::Value;

/// One value for one placeholder, typed as the layout produced it.
#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    /// SQL NULL.
    Null,
    /// Exact text.
    Text(String),
    Integer(i64),
    /// Unsigned integer, exact through u64::MAX.
    Unsigned(u64),
    /// Floating point; non-finite only where the format keeps it (a row profile's `non_finite`).
    Float(f64),
    /// Boolean; the driver writes it as the column's type needs.
    Bool(bool),
    /// Raw bytes, for a bytes column (a row profile's `bytes = "raw"`).
    Bytes(Vec<u8>),
}
impl Param {
    /// From a layout value; `text` keeps numbers as exact text for text columns.
    pub fn from_value(value: Value, text: bool) -> Result<Self, Error> {
        Ok(match value {
            Value::Null => Self::Null,
            Value::String(s) => Self::Text(s),
            Value::Number(n) if text => Self::Text(n.to_string()),
            Value::Bool(b) if text => Self::Text(b.to_string()),
            Value::Bool(b) => Self::Bool(b),
            Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
                (Some(i), ..) => Self::Integer(i),
                (None, Some(u), _) => Self::Unsigned(u),
                (None, None, Some(f)) if f.is_finite() => Self::Float(f),
                _ => return Err(Error::Detail("unsupported number".into())),
            },
            _ => return Err(Error::Detail("unsupported scalar".into())),
        })
    }
    /// Plain text of a non-null value, as a text column stores it.
    pub fn text(&self) -> Option<String> {
        match self {
            Self::Null => None,
            Self::Text(s) => Some(s.clone()),
            Self::Integer(i) => Some(i.to_string()),
            Self::Unsigned(u) => Some(u.to_string()),
            Self::Float(f) => Some(f.to_string()),
            Self::Bool(b) => Some(b.to_string()),
            Self::Bytes(b) => Some(kyubi_fs::hex::encode(b)),
        }
    }
}

/// Code of the answer given when a value cannot be written safely; always "never accepted".
pub const UNWRITABLE: &str = "unwritable-value";

/// How a profile's statements carry values. Data in the profile, chosen per dialect.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ValuePlan {
    /// Values go to the driver as parameters, never into the statement text.
    Bound {
        /// Placeholder spelling: `$` ($1, $2 …), `?`, or `@P` (@P1, @P2 …).
        placeholder: String,
    },
    /// Only where a driver cannot bind: values are written into the statement by one
    /// escaping function for the dialect.
    Escaped {
        /// `double-quote` (a `'` becomes `''`; backslash must be plain text in this
        /// dialect) or `double-quote-and-backslash` (also `\` becomes `\\`).
        escape: String,
        /// Words a `prepare` statement must contain for the escaping to be safe, for
        /// example the session setting that makes backslash plain text.
        #[serde(default)]
        requires: Vec<String>,
    },
}
impl ValuePlan {
    /// Refuse, at load, a profile that lacks what its choice needs.
    pub fn validate(&self, prepare: &[String]) -> Result<(), Error> {
        match self {
            Self::Bound { placeholder } => {
                if !matches!(placeholder.as_str(), "$" | "?" | "@P") {
                    return Err(Error::Detail(format!(
                        "SQL profile: unknown placeholder {placeholder}"
                    )));
                }
            }
            Self::Escaped { escape, requires } => {
                if !matches!(
                    escape.as_str(),
                    "double-quote" | "double-quote-and-backslash"
                ) {
                    return Err(Error::Detail(format!(
                        "SQL profile: unknown escaping function {escape}"
                    )));
                }
                for word in requires {
                    if !prepare.iter().any(|sql| sql.contains(word.as_str())) {
                        return Err(Error::Detail(format!(
                            "SQL profile escapes values but no prepare statement sets {word}"
                        )));
                    }
                }
            }
        }
        Ok(())
    }
    /// Whether values are bound (the driver must support parameters).
    pub fn bound(&self) -> bool {
        matches!(self, Self::Bound { .. })
    }
}

/// Collects one statement's values while its template is rendered.
pub struct Binder<'a> {
    plan: &'a SqlPlan,
    /// Values in placeholder order; empty for an escaped profile.
    pub params: Vec<Param>,
}
impl<'a> Binder<'a> {
    /// Start one statement.
    pub fn new(plan: &'a SqlPlan) -> Self {
        Self {
            plan,
            params: Vec::new(),
        }
    }
    /// The text that stands for `value` in the statement.
    pub fn value(&mut self, value: Param) -> Result<String, Error> {
        match &self.plan.values {
            ValuePlan::Bound { placeholder } => {
                self.params.push(value);
                Ok(match placeholder.as_str() {
                    "?" => "?".into(),
                    prefix => format!("{prefix}{}", self.params.len()),
                })
            }
            ValuePlan::Escaped { escape, .. } => Ok(match value {
                Param::Null => "NULL".into(),
                Param::Integer(i) => i.to_string(),
                Param::Unsigned(u) => u.to_string(),
                Param::Float(f) => f.to_string(),
                Param::Bool(true) => self.plan.true_literal.clone(),
                Param::Bool(false) => self.plan.false_literal.clone(),
                // No escaping function writes bytes: refused, never written as their text.
                Param::Bytes(_) => {
                    return Err(crate::answered(
                        UNWRITABLE,
                        "bytes cannot be written by this profile's escaping",
                    ));
                }
                Param::Text(text) => {
                    if text.contains('\0') {
                        return Err(crate::answered(
                            UNWRITABLE,
                            "a NUL character cannot be written by this profile's escaping",
                        ));
                    }
                    let mut quoted = text.replace('\'', "''");
                    if escape == "double-quote-and-backslash" {
                        quoted = quoted.replace('\\', "\\\\");
                    }
                    format!("{}'{quoted}'", self.plan.string_prefix)
                }
            }),
        }
    }
}
