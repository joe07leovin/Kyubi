//! Whether what an output's own encoder produced reads as its edge schema says (hole 47): each
//! output's test runs the package's real encoder on a sealed reading, reads the bytes back in the
//! target's own terms (JSON, line protocol, a file schema, protobuf datatypes) into central
//! types, and compares them here. One rule for every output; never a copy of the schema checked
//! against itself.
use std::collections::BTreeMap;

use crate::{Central, EdgeSchema};

/// What an encoder produced, by field name: the central type the bytes read as.
pub type Found = BTreeMap<String, String>;

/// One field the output does not write as its edge schema says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disagreement {
    /// A required field is not in what was written.
    Missing(String),
    /// A field was written as one central type; the edge schema says it describes as another.
    Type {
        /// The field.
        field: String,
        /// What the edge schema says it describes as.
        said: String,
        /// What the bytes read as.
        written: String,
    },
}

impl std::fmt::Display for Disagreement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(field) => write!(f, "`{field}` is required but not written"),
            Self::Type {
                field,
                said,
                written,
            } => write!(
                f,
                "`{field}` is written as {written}; the edge schema says it describes as {said}"
            ),
        }
    }
}

/// Every disagreement between `found` (one record as written) and `schema`: a required field not
/// written, or a written field whose type does not fit what the schema says it describes as.
/// Which promised fields an output never writes is [`never`], over all the records it wrote.
#[must_use]
pub fn check(schema: &EdgeSchema, found: &Found) -> Vec<Disagreement> {
    check_record(schema, found, &Found::new())
}

/// [`check`], where `own` gives the type a field must have for this record instead of the
/// schema's: a reading's value is written in the type the reading itself has (an integer, a
/// flag, text), which no single schema type can say.
#[must_use]
pub fn check_record(schema: &EdgeSchema, found: &Found, own: &Found) -> Vec<Disagreement> {
    let mut out = Vec::new();
    for field in &schema.field {
        match found.get(&field.name) {
            None if field.required => out.push(Disagreement::Missing(field.name.clone())),
            None => {}
            Some(written) => {
                let said = own
                    .get(&field.name)
                    .map_or_else(|| field.described(), String::as_str);
                if said != written && !Central::fits(written, said) {
                    out.push(Disagreement::Type {
                        field: field.name.clone(),
                        said: said.to_owned(),
                        written: written.clone(),
                    });
                }
            }
        }
    }
    out
}

/// The fields `schema` promises outbound (a field mapped from a central part) that `written`
/// (every field name an output wrote, over all its records) never holds.
#[must_use]
pub fn never<'a>(
    schema: &'a EdgeSchema,
    written: &std::collections::BTreeSet<String>,
) -> Vec<&'a str> {
    schema
        .field
        .iter()
        .filter(|f| f.from.is_some() && f.faces(crate::Direction::Out))
        .filter(|f| !written.contains(&f.name))
        .map(|f| f.name.as_str())
        .collect()
}

/// The central type a JSON value reads as; None for null (nothing written) and for a nested
/// object or list (not a field's value).
#[must_use]
pub fn json_type(value: &serde_json::Value) -> Option<&'static str> {
    use serde_json::Value;
    match value {
        Value::Bool(_) => Some("flag"),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some("integer"),
        Value::Number(_) => Some("number"),
        Value::String(_) => Some("text"),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

/// A JSON body as [`Found`]: each key with a value under its full path (`payload.value` is the
/// key `value` of the object `payload`), read `depth` nested objects deep (the setting
/// `json_depth`). A nested key never stands for an outer one: a field is matched only where the
/// body really holds it.
#[must_use]
pub fn json(body: &serde_json::Value, depth: usize) -> Found {
    fn walk(prefix: &str, value: &serde_json::Value, out: &mut Found, depth: usize, most: usize) {
        let Some(map) = value.as_object() else {
            return;
        };
        for (key, item) in map {
            let path = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            if let Some(kind) = json_type(item) {
                out.insert(path, kind.to_owned());
            } else if depth < most {
                walk(&path, item, out, depth + 1, most);
            }
        }
    }
    let mut out = Found::new();
    walk("", body, &mut out, 0, depth);
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::json;

    /// How deep a body is read is the setting, not a number in the code: a key five objects
    /// down is read under a depth of five and not under the shipped four.
    #[test]
    fn json_reads_as_deep_as_the_setting_says() {
        let body = serde_json::json!({"a": {"b": {"c": {"d": {"e": {"f": 1}}}}}, "top": true});
        let shipped = crate::Settings::shipped().unwrap().json_depth;
        assert_eq!(shipped, 4);
        assert!(!json(&body, shipped).contains_key("a.b.c.d.e.f"));
        assert_eq!(json(&body, 5)["a.b.c.d.e.f"], "integer");
        assert_eq!(json(&body, 0).keys().collect::<Vec<_>>(), ["top"]);
    }
}
