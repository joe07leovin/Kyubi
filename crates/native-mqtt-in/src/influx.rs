//! Line protocol over MQTT: a grammar no layout file can state (escaping, typed field
//! suffixes), so it is one decoder module behind the shared translation port. A point's
//! key is the same unambiguous triple the HTTP line-protocol source uses: measurement,
//! sorted tag set and field.
use kyubi_clr::{
    Error, Limits,
    profile::{Capability, Language, Model, Wire},
};
use kyubi_core::Hash32;
use serde_json::value::RawValue;
use std::collections::BTreeMap;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[allow(dead_code, reason = "names this module; checked by the loader")]
    decoder: String,
    path: Vec<String>,
}

/// Line-protocol decoder module.
#[derive(Debug)]
pub struct LineProtocol {
    path: String,
    limits: Limits,
    digest: Hash32,
}

impl LineProtocol {
    /// Load the module file: the topic the lines travel on.
    /// # Errors
    /// Malformed file or an invalid topic segment.
    pub fn load(bytes: &[u8], limits: Limits) -> Result<Self, Error> {
        let config: Config = serde_json::from_slice(bytes)?;
        if config.path.is_empty()
            || config.path.len() > limits.depth
            || config.path.iter().any(|s| {
                s.is_empty() || s.len() > limits.text_bytes || s.contains(['/', '+', '#', '{'])
            })
        {
            return Err(Error::Document("invalid wire path segment"));
        }
        Ok(Self {
            path: config.path.join("/"),
            limits,
            digest: kyubi_clr::digest(bytes),
        })
    }
}

/// The unambiguous point key: measurement, sorted tag set and field.
/// # Errors
/// The parts cannot be serialized.
pub fn point_key(
    measurement: &str,
    tags: &BTreeMap<String, String>,
    field: &str,
) -> Result<String, Error> {
    Ok(kyubi_line_protocol::point_key(measurement, tags, field)?)
}

fn escape(text: &str, special: &[char]) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if special.contains(&c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

impl Language for LineProtocol {
    fn digest(&self) -> Hash32 {
        self.digest
    }
    fn capability(&self) -> Capability {
        Capability::Both
    }
    fn fidelity(&self) -> &'static str {
        "semantic round trip of measurement, tags, field, value and millisecond time; times finer than a millisecond are cut, unsigned integers re-encode as signed integers, one line per value"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        let mut all = self.decode_all(wire)?;
        match all.len() {
            1 => all.pop().ok_or(Error::Wire("no record")),
            _ => Err(Error::Wire("expected exactly one record")),
        }
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        self.encode_all(std::slice::from_ref(model))
    }
    fn decode_all(&self, wire: &Wire) -> Result<Vec<Model>, Error> {
        if wire.bytes.len() > self.limits.message_bytes {
            return Err(Error::Budget("message bytes"));
        }
        if !wire.path.is_empty() && wire.path != self.path {
            return Err(Error::Wire("path does not match profile"));
        }
        let text = std::str::from_utf8(&wire.bytes).map_err(|_| Error::Wire("UTF-8 required"))?;
        let mut out = Vec::new();
        for line in text.split('\n') {
            // The one shared line codec; a refused line refuses the whole message.
            let Some(parsed) = kyubi_line_protocol::parse(line).map_err(|cause| {
                Error::Wire(if cause == "duplicate_field" {
                    "duplicate field"
                } else {
                    "line syntax"
                })
            })?
            else {
                continue;
            };
            let time_ms = parsed.timestamp.map(|ns| ns.div_euclid(1_000_000));
            for (field, value) in &parsed.fields {
                let value = value
                    .as_ref()
                    .map_err(|_| Error::Wire("non-finite float"))?;
                let key = point_key(&parsed.measurement, &parsed.tags, field)?;
                if key.len() > self.limits.text_bytes {
                    return Err(Error::Budget("key bytes"));
                }
                out.push(Model {
                    key,
                    value: RawValue::from_string(serde_json::to_string(&value.value)?)?,
                    time_ms,
                    quality: None,
                    unit: None,
                    status: None,
                });
                if out.len() > self.limits.channels {
                    return Err(Error::Budget("records per message"));
                }
            }
        }
        if out.is_empty() {
            return Err(Error::Wire("no line"));
        }
        Ok(out)
    }
    fn encode_all(&self, models: &[Model]) -> Result<Wire, Error> {
        if models.is_empty() || models.len() > self.limits.channels {
            return Err(Error::Budget("records per message"));
        }
        let mut lines = Vec::with_capacity(models.len());
        for model in models {
            let (measurement, tags, field): (String, BTreeMap<String, String>, String) =
                serde_json::from_str(&model.key).map_err(|_| Error::Wire("key is not a point"))?;
            let text = model.value.get();
            let value = match serde_json::from_str::<serde_json::Value>(text)? {
                serde_json::Value::String(s) => format!("\"{}\"", escape(&s, &['"', '\\'])),
                serde_json::Value::Bool(b) => b.to_string(),
                serde_json::Value::Number(n) if n.is_f64() => text.to_owned(),
                serde_json::Value::Number(_) => format!("{text}i"),
                _ => return Err(Error::Wire("line protocol holds scalars only")),
            };
            let mut line = escape(&measurement, &[',', ' ']);
            for (k, v) in &tags {
                line.push(',');
                line.push_str(&escape(k, &[',', '=', ' ']));
                line.push('=');
                line.push_str(&escape(v, &[',', '=', ' ']));
            }
            line.push(' ');
            line.push_str(&escape(&field, &[',', '=', ' ']));
            line.push('=');
            line.push_str(&value);
            if let Some(ms) = model.time_ms {
                line.push(' ');
                line.push_str(
                    &ms.checked_mul(1_000_000)
                        .ok_or(Error::Wire("time overflow"))?
                        .to_string(),
                );
            }
            lines.push(line);
        }
        let bytes = lines.join("\n").into_bytes();
        if bytes.len() > self.limits.message_bytes {
            return Err(Error::Budget("encoded bytes"));
        }
        Ok(Wire {
            path: self.path.clone(),
            bytes,
        })
    }
}
