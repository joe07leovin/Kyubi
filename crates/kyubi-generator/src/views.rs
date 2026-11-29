//! The model views templates read: a small, versioned, read-only picture of a site. Built by
//! the caller (the composition root reads the model from the log); this crate never reads the
//! log itself. A field added to a view keeps its version; a field renamed or removed is a new
//! version, and packs say which they read.
use crate::{Error, Limits, fail};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// Each view and its version.
pub const VERSIONS: &[(&str, u32)] = &[
    ("site", 1),
    ("outputs", 1),
    ("display_names", 1),
    ("machines", 1),
    ("area_signals", 1),
    ("kind_signals", 1),
    ("process_machines", 1),
    ("process_areas", 1),
    ("machine_kinds", 1),
    ("reading_format", 1),
    ("signals", 1),
    ("schemas", 1),
    ("relations", 1),
    ("diagram", 1),
    ("devices", 1),
];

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
    /// Publication path rendered by the selected schema, when resolved.
    pub publication_path: Option<String>,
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
    /// Label for this output, including where it came from. The measure alias stays stable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measure_label: Option<kyubi_context_contract::RenderedLabel>,
    /// Whether both ends of the engineering range are known.
    pub range: bool,
    /// An identifier unique in the set (`S1`, `S2`… in name order), for formats that need IDs.
    pub xid: String,
    /// The same, lower case (`s1`), to build an id inside a template's text (`{{id s.key}}`).
    pub key: String,
}

/// A source device: the signals read from it, for targets that group tags by connection.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Device {
    /// Its id (the source device's).
    pub id: String,
    /// An identifier unique in the set (`D1`, `D2`… in id order), for formats that need IDs.
    pub xid: String,
    /// The same, lower case (`d1`), to build an id inside a template's text.
    pub key: String,
    /// Its signals, by name.
    pub signals: Vec<Signal>,
}

/// A machine: a path with signals under it, or with none when a source declared it and no
/// tag is mapped to it yet.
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
    /// An identifier unique in the set (`M1`, `M2`… in path order), for formats that need IDs.
    pub xid: String,
    /// Its kind in the model, when confirmed.
    pub kind: Option<String>,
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

/// A relation between two machines (a pipe, a feed, a conveyor), as the model holds it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Relation {
    /// From this machine's path.
    pub from: String,
    /// To this machine's path.
    pub to: String,
    /// What the relation is.
    pub kind: String,
    /// Forward wording from the selected context schema.
    pub forward: Option<String>,
    /// Reverse wording from the selected context schema.
    pub back: Option<String>,
    /// The `from` machine's `xid`.
    pub from_xid: String,
    /// The `to` machine's `xid`.
    pub to_xid: String,
}

/// A filed source point in its frame, relative to the upper left in source thousandths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawingPoint {
    /// Drawing version and frame identity; frames from unrelated drawings cannot be overlaid.
    pub frame: (String, String),
    /// Offsets measured in the same units as the frame size.
    pub offset: [i128; 2],
    /// Width and height of the source frame.
    pub size: [i128; 2],
}

/// Every view of one site, as one model position.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Views {
    /// Physical names by role from the selected output. Absent until its layout is verified.
    pub outputs: Option<BTreeMap<String, String>>,
    /// Each point as the selected output publishes it (`source_device`, `source_address` and how a
    /// screen reads it: `topic`, `device`, `metric`...), from the output's own answer.
    #[serde(skip)]
    pub output_points: Vec<BTreeMap<String, String>>,
    /// What the selected output's answer was made from (`map`, `settings`, `mapping`, `package`
    /// digests): stamped into the set so a screen knows the map it was made from.
    #[serde(skip)]
    pub made_from: Option<BTreeMap<String, String>>,
    /// Drawing points indexed by the explicitly confirmed machine path.
    #[serde(skip)]
    pub drawing_points: BTreeMap<String, DrawingPoint>,
    /// Operator-facing site and hierarchy names keyed by their stable model paths.
    pub display_names: BTreeMap<String, String>,
    /// Selected site dictionary's runtime representation folder.
    #[serde(skip)]
    pub representation_folder: Option<std::path::PathBuf>,
    /// Parent relations from the selected site ontology.
    #[serde(skip)]
    pub parents: BTreeMap<String, String>,
    /// Member meanings from the selected site ontology.
    #[serde(skip)]
    pub meanings: BTreeMap<String, String>,
    /// The site.
    pub site: Site,
    /// Its machines, by path.
    pub machines: Vec<Machine>,
    /// Its signals, by name.
    pub signals: Vec<Signal>,
    /// Its schemas, by name.
    pub schemas: Vec<Schema>,
    /// Relations between its machines, by `from`, `to`, `kind`.
    pub relations: Vec<Relation>,
    /// Its source devices, by id, each with its signals.
    pub devices: Vec<Device>,
}

impl Views {
    /// The views of `site` from its signals and schemas; machines are the signals' paths.
    pub fn new(site: Site, mut signals: Vec<Signal>, mut schemas: Vec<Schema>) -> Self {
        signals.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.device.cmp(&b.device)));
        schemas.sort_by(|a, b| a.name.cmp(&b.name));
        for (at, signal) in signals.iter_mut().enumerate() {
            signal.range = signal.low.is_some() && signal.high.is_some();
            signal.xid = format!("S{}", at + 1);
            signal.key = signal.xid.to_lowercase();
        }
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
                    xid: String::new(),
                    kind: None,
                    id,
                    levels,
                    signals,
                }
            })
            .collect::<Vec<Machine>>();
        let mut devices: BTreeMap<String, Vec<Signal>> = BTreeMap::new();
        for signal in &signals {
            devices
                .entry(signal.device.clone())
                .or_default()
                .push(signal.clone());
        }
        let devices = devices
            .into_iter()
            .enumerate()
            .map(|(at, (id, signals))| Device {
                id,
                xid: format!("D{}", at + 1),
                key: format!("d{}", at + 1),
                signals,
            })
            .collect();
        let mut views = Self {
            outputs: None,
            output_points: Vec::new(),
            made_from: None,
            drawing_points: BTreeMap::new(),
            display_names: BTreeMap::new(),
            representation_folder: None,
            parents: BTreeMap::new(),
            meanings: BTreeMap::new(),
            site,
            machines,
            signals,
            schemas,
            relations: Vec::new(),
            devices,
        };
        for (at, machine) in views.machines.iter_mut().enumerate() {
            machine.xid = format!("M{}", at + 1);
        }
        views
    }

    /// Apply the selected site ontology parent relations.
    pub fn with_parents(mut self, parents: BTreeMap<String, String>) -> Self {
        self.parents = parents;
        self
    }

    /// The machines' confirmed kinds, by path (a path with no machine is ignored).
    #[must_use]
    pub fn with_kinds(mut self, kinds: &BTreeMap<String, String>) -> Self {
        for machine in &mut self.machines {
            machine.kind = kinds.get(&machine.id).cloned();
        }
        self
    }

    /// Machines the model holds because a source declared them, as (path segments, kind). A
    /// path that is a machine already keeps its signals and takes the kind when it has none;
    /// one that is not becomes a machine with no signals: known, not measured. Call it before
    /// the relations are given, since it numbers the machines again in path order.
    #[must_use]
    pub fn with_declared(mut self, declared: Vec<(Vec<String>, Option<String>)>) -> Self {
        for (levels, kind) in declared {
            let id = levels.join("/");
            if id.is_empty() {
                continue;
            }
            match self.machines.iter_mut().find(|machine| machine.id == id) {
                Some(machine) => {
                    if machine.kind.is_none() {
                        machine.kind = kind;
                    }
                }
                None => self.machines.push(Machine {
                    name: levels.last().cloned().unwrap_or_default(),
                    flat: levels.join("_"),
                    xid: String::new(),
                    kind,
                    id,
                    levels,
                    signals: Vec::new(),
                }),
            }
        }
        self.machines.sort_by(|a, b| a.id.cmp(&b.id));
        for (at, machine) in self.machines.iter_mut().enumerate() {
            machine.xid = format!("M{}", at + 1);
        }
        self
    }

    /// Relations between machines, as (from path, to path, kind); one naming a path that is not
    /// a machine is left out. A declared machine with no signals is a machine: give them first.
    #[must_use]
    pub fn with_relations(mut self, relations: Vec<(String, String, String)>) -> Self {
        let xid = |path: &str| {
            self.machines
                .iter()
                .find(|m| m.id == path)
                .map(|m| m.xid.clone())
        };
        let mut found: Vec<Relation> = relations
            .into_iter()
            .filter_map(|(from, to, kind)| {
                Some(Relation {
                    forward: None,
                    back: None,
                    from_xid: xid(&from)?,
                    to_xid: xid(&to)?,
                    from,
                    to,
                    kind,
                })
            })
            .collect();
        found.sort_by(|a, b| (&a.from, &a.to, &a.kind).cmp(&(&b.from, &b.to, &b.kind)));
        found.dedup();
        self.relations = found;
        self
    }

    /// Stable upstream-first order. Cycles are drawn once and retain their remaining edges.
    pub(crate) fn process_machines(&self) -> Vec<&Machine> {
        use std::collections::{BTreeMap, BTreeSet};
        let mut remaining: BTreeMap<_, _> = self
            .machines
            .iter()
            .map(|m| (m.id.as_str(), (m, 0usize)))
            .collect();
        let mut outgoing: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for edge in &self.relations {
            if let Some((_, degree)) = remaining.get_mut(edge.to.as_str()) {
                *degree += 1;
                outgoing.entry(&edge.from).or_default().push(&edge.to);
            }
        }
        let mut ready: BTreeSet<_> = remaining
            .iter()
            .filter(|(_, (_, d))| *d == 0)
            .map(|(&id, _)| id)
            .collect();
        let mut ordered = Vec::new();
        while let Some(id) = ready
            .pop_first()
            .or_else(|| remaining.keys().next().copied())
        {
            if let Some((machine, _)) = remaining.remove(id) {
                ordered.push(machine);
                for &next in outgoing.get(id).into_iter().flatten() {
                    if let Some((_, degree)) = remaining.get_mut(next) {
                        *degree -= 1;
                        if *degree == 0 {
                            ready.insert(next);
                        }
                    }
                }
            }
        }
        ordered
    }

    /// Signals grouped by their immediate process area or confirmed machine kind.
    /// Prefix the id with the grouping so identical area and kind labels remain distinct.
    pub(crate) fn grouped_signals(&self, view: &str) -> Value {
        let mut groups: BTreeMap<&str, Vec<&Signal>> = BTreeMap::new();
        for machine in &self.machines {
            let key = match view {
                "kind_signals" => machine.kind.as_deref(),
                _ => machine.id.rsplit_once('/').map(|(area, _)| area),
            };
            if let Some(key) = key {
                groups.entry(key).or_default().extend(&machine.signals);
            }
        }
        Value::Array(groups.into_iter().map(|(name, signals)| {
            serde_json::json!({"id": format!("{view}/{name}"), "name": name, "signals": signals})
        }).collect())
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
