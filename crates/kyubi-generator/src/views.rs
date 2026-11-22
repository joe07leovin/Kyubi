//! The model views templates read: a small, versioned, read-only picture of a site. Built by
//! the caller (the composition root reads the model from the log); this crate never reads the
//! log itself. A field added to a view keeps its version; a field renamed or removed is a new
//! version, and packs say which they read.
use crate::{Error, Limits, fail};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// Each view and its version.
pub const VERSIONS: &[(&str, u32)] =
    &[("site", 1), ("machines", 1), ("signals", 1), ("schemas", 1)];

/// The site.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Site {
    /// Its id (the edge's).
    pub id: String,
    /// What people call it.
    pub name: String,
}

/// One signal: a channel with its confirmed meaning.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Signal {
    /// Its full name (the confirmed path, segments joined with `/`), or its address when unnamed.
    pub name: String,
    /// The machine it belongs to: the path above its last segment (empty when unnamed).
    pub machine: String,
    /// Its own name: the path's last segment.
    pub leaf: String,
    /// The source device.
    pub device: String,
    /// Its address there.
    pub address: String,
    /// What it holds: Kyubi's encoding name (`f32be`, `i16be`, `bool`…), when known.
    pub encoding: Option<String>,
    /// Its unit, free text.
    pub unit: Option<String>,
    /// Its UCUM unit code.
    pub ucum: Option<String>,
    /// The engineering range.
    pub low: Option<f64>,
    /// The engineering range.
    pub high: Option<f64>,
    /// The confirmed measure from the dictionary.
    pub measure: Option<String>,
    /// Whether both ends of the engineering range are known.
    pub range: bool,
}

/// A machine: a path with signals under it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Machine {
    /// Its path.
    pub id: String,
    /// Its own name: the path's last segment.
    pub name: String,
    /// The path's segments, top first.
    pub levels: Vec<String>,
    /// The segments joined with `_`, for targets whose names cannot hold `/`.
    pub flat: String,
    /// Its signals, by name.
    pub signals: Vec<Signal>,
}

/// One schema field.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Field {
    /// Its name.
    pub name: String,
    /// Its logical type, or the type it refers to.
    pub kind: String,
    /// Whether it refers to another type.
    pub reference: bool,
}

/// One declared schema type (a thing or a relation).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Schema {
    /// Its name.
    pub name: String,
    /// Its fields, by name.
    pub fields: Vec<Field>,
}

/// Every view of one site, as one model position.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Views {
    /// The site.
    pub site: Site,
    /// Its machines, by path.
    pub machines: Vec<Machine>,
    /// Its signals, by name.
    pub signals: Vec<Signal>,
    /// Its schemas, by name.
    pub schemas: Vec<Schema>,
}

impl Views {
    /// The views of `site` from its signals and schemas; machines are the signals' paths.
    pub fn new(site: Site, mut signals: Vec<Signal>, mut schemas: Vec<Schema>) -> Self {
        for signal in &mut signals {
            signal.range = signal.low.is_some() && signal.high.is_some();
        }
        signals.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.device.cmp(&b.device)));
        schemas.sort_by(|a, b| a.name.cmp(&b.name));
        for schema in &mut schemas {
            schema.fields.sort_by(|a, b| a.name.cmp(&b.name));
        }
        let mut machines: BTreeMap<String, Vec<Signal>> = BTreeMap::new();
        for signal in signals.iter().filter(|s| !s.machine.is_empty()) {
            machines
                .entry(signal.machine.clone())
                .or_default()
                .push(signal.clone());
        }
        let machines = machines
            .into_iter()
            .map(|(id, signals)| {
                let levels: Vec<String> = id.split('/').map(str::to_owned).collect();
                Machine {
                    name: levels.last().cloned().unwrap_or_default(),
                    flat: levels.join("_"),
                    id,
                    levels,
                    signals,
                }
            })
            .collect();
        Self {
            site,
            machines,
            signals,
            schemas,
        }
    }

    /// The views as the template context's values.
    pub(crate) fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Within the limits.
    pub(crate) fn check(&self, limits: Limits) -> Result<(), Error> {
        if self.signals.len() > limits.items || self.machines.len() > limits.items {
            return Err(fail!(
                "the model holds more than {} machines or signals",
                limits.items
            ));
        }
        Ok(())
    }
}
