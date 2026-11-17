//! Schema order is captured explicitly, independently of serde_json's map implementation.
use crate::document::Error;
use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, Visitor},
};
use serde_json::Value;
use std::fmt;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct Schema {
    #[serde(default, deserialize_with = "properties")]
    properties: Vec<(String, Schema)>,
    #[serde(default)]
    items: Option<Box<Schema>>,
    #[serde(rename = "additionalProperties", default)]
    additional: Option<Additional>,
    #[serde(rename = "oneOf", default)]
    alternatives: Vec<Schema>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
}
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Additional {
    Schema(Box<Schema>),
    Flag(bool),
}
fn properties<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<(String, Schema)>, D::Error> {
    struct Ordered;
    impl<'de> Visitor<'de> for Ordered {
        type Value = Vec<(String, Schema)>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("schema properties")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(pair) = map.next_entry()? {
                out.push(pair);
            }
            Ok(out)
        }
    }
    d.deserialize_map(Ordered)
}
impl Schema {
    fn selected<'a>(&'a self, value: &Value) -> &'a Self {
        self.alternatives
            .iter()
            .find(|s| match value {
                Value::Object(m) => {
                    s.kind.as_deref() == Some("object")
                        && m.keys().all(|k| s.properties.iter().any(|(p, _)| p == k))
                }
                Value::String(_) => s.kind.as_deref() == Some("string"),
                _ => false,
            })
            .unwrap_or(self)
    }
    fn child(&self, key: &str) -> Option<&Schema> {
        self.properties
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, s)| s)
            .or_else(|| match &self.additional {
                Some(Additional::Schema(s)) => Some(s.as_ref()),
                Some(Additional::Flag(allowed)) => {
                    let _ = allowed;
                    None
                }
                None => None,
            })
    }
    pub(crate) fn keys<'a>(&self, value: &'a Value) -> Vec<&'a str> {
        let Some(map) = value.as_object() else {
            return Vec::new();
        };
        let mut keys: Vec<_> = self
            .properties
            .iter()
            .filter_map(|(k, _)| map.get_key_value(k).map(|(k, _)| k.as_str()))
            .collect();
        let mut names: Vec<_> = map
            .keys()
            .map(String::as_str)
            .filter(|k| !keys.contains(k))
            .collect();
        // Open names have no schema property order; UTF-8 byte order is frozen explicitly.
        names.sort_unstable();
        keys.extend(names);
        keys
    }
    pub(crate) fn integers(&self, value: &Value, path: &str) -> Result<(), Error> {
        let schema = self.selected(value);
        if schema.kind.as_deref() == Some("integer") && !value.is_i64() && !value.is_u64() {
            return Err(Error::IntegerText(path.into()));
        }
        match value {
            Value::Object(map) => {
                for (key, v) in map {
                    if let Some(s) = schema.child(key) {
                        s.integers(v, &format!("{path}/{key}"))?;
                    }
                }
            }
            Value::Array(items) => {
                if let Some(s) = &schema.items {
                    for (i, v) in items.iter().enumerate() {
                        s.integers(v, &format!("{path}/{i}"))?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub(crate) fn write(&self, value: &Value, out: &mut String) -> Result<(), Error> {
        let schema = self.selected(value);
        match value {
            Value::Object(map) => {
                out.push('{');
                let mut first = true;
                for key in schema.keys(value) {
                    let v = &map[key];
                    if empty(v) {
                        continue;
                    }
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    out.push_str(&serde_json::to_string(key)?);
                    out.push(':');
                    schema
                        .child(key)
                        .unwrap_or(&Schema::default())
                        .write(v, out)?;
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for (i, v) in items.iter().enumerate() {
                    if i != 0 {
                        out.push(',');
                    }
                    schema
                        .items
                        .as_deref()
                        .unwrap_or(&Schema::default())
                        .write(v, out)?;
                }
                out.push(']');
            }
            Value::Number(n) if n.is_f64() => {
                // f64 Display uses a shortest round-trippable decimal and normalizes whole numbers.
                let number = n
                    .as_f64()
                    .ok_or_else(|| Error::IntegerText("number".into()))?;
                out.push_str(&if number == 0.0 {
                    "0".into()
                } else {
                    number.to_string()
                });
            }
            _ => out.push_str(&serde_json::to_string(value)?),
        }
        Ok(())
    }
    pub(crate) fn root(&self, value: &Value) -> Result<Vec<u8>, Error> {
        let mut out = String::new();
        for key in self.keys(value) {
            if empty(&value[key]) {
                continue;
            }
            out.push_str(&serde_json::to_string(key)?);
            out.push_str(": ");
            self.child(key)
                .unwrap_or(&Schema::default())
                .write(&value[key], &mut out)?;
            out.push('\n');
        }
        Ok(out.into_bytes())
    }
}
fn empty(value: &Value) -> bool {
    value.as_object().is_some_and(|v| v.is_empty())
        || value.as_array().is_some_and(|v| v.is_empty())
}
