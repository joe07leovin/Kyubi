//! Resolve read-only visual representations for the kinds actually used at a site.
use crate::{Error, Limits, fail, views::Views};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Faceplate {
    parent: Option<String>,
    symbol: Option<String>,
    #[serde(default)]
    first: Vec<String>,
    #[serde(default)]
    parts: Vec<String>,
}

#[derive(Deserialize)]
struct Symbol {
    status: String,
    licence: String,
    sha256: String,
    uri: String,
}

impl Symbol {
    fn image(&self) -> Option<&str> {
        (self.status == "cleared"
            && !self.licence.is_empty()
            && self.sha256.len() == 64
            && self.uri.starts_with("data:image/svg+xml;base64,"))
        .then_some(self.uri.as_str())
    }
}

#[derive(Deserialize)]
struct Representations {
    kinds: BTreeMap<String, Faceplate>,
    meanings: BTreeMap<String, String>,
    widgets: BTreeMap<String, String>,
    numeric_encodings: BTreeSet<String>,
    symbols: BTreeMap<String, Symbol>,
}

pub(crate) fn project(
    model: &Views,
    overrides: &BTreeMap<String, Faceplate>,
    limits: Limits,
) -> Result<Value, Error> {
    let data: Representations = serde_json::from_str(include_str!(
        "../../../ontology/representations/ont-001/pack.json"
    ))
    .map_err(|e| fail!("invalid representation pack: {e}"))?;
    let mut groups = BTreeMap::new();
    for machine in &model.machines {
        let kind = machine.kind.as_deref().unwrap_or("");
        groups.entry(kind).or_insert_with(Vec::new).push(machine);
    }
    let mut kinds = Vec::new();
    let mut addresses = BTreeSet::new();
    for (kind, machines) in groups {
        if kind.len() > limits.name_chars || kind.chars().any(char::is_control) {
            return Err(fail!("kind name exceeds limits or contains controls"));
        }
        let mut order = Vec::new();
        let mut parts = BTreeSet::new();
        let mut symbol = None;
        let mut seen = BTreeSet::new();
        let mut ancestor = Some(kind);
        while let Some(name) = ancestor {
            if !seen.insert(name) {
                return Err(fail!("cycle in faceplate ancestry"));
            }
            let base = data.kinds.get(name);
            for rule in overrides.get(name).into_iter().chain(base) {
                symbol = symbol.or(rule.symbol.as_ref());
                for member in &rule.first {
                    if !order.contains(member) {
                        order.push(member.clone());
                    }
                }
                parts.extend(rule.parts.iter().cloned());
            }
            ancestor = model
                .parents
                .get(name)
                .or_else(|| base.and_then(|r| r.parent.as_ref()))
                .map(String::as_str);
        }
        let known = seen
            .iter()
            .any(|name| data.kinds.contains_key(*name) || overrides.contains_key(*name));
        let image = symbol
            .and_then(|id| data.symbols.get(id))
            .and_then(Symbol::image);
        let mut members = BTreeMap::new();
        for machine in &machines {
            for signal in &machine.signals {
                let name = signal.measure.as_deref().unwrap_or(&signal.leaf);
                if name.is_empty()
                    || name.len() > limits.name_chars
                    || name.contains(['/', '{', '}', '[', ']', '#', '+'])
                    || name.chars().any(char::is_control)
                {
                    return Err(fail!("member name cannot form a bounded tag binding"));
                }
                let meaning = model
                    .meanings
                    .get(name)
                    .or_else(|| data.meanings.get(name))
                    .map(String::as_str)
                    .unwrap_or("unknown");
                let role = if !known {
                    "unknown"
                } else if signal.encoding.as_deref() == Some("bool")
                    && !matches!(meaning, "setpoint" | "command" | "alarm")
                {
                    "boolean"
                } else {
                    meaning
                };
                let widget = data
                    .widgets
                    .get(role)
                    .ok_or_else(|| fail!("missing widget for {role}"))?;
                let metric = json!({"name":name, "encoding":signal.encoding, "meaning":meaning,
                    "widget":widget,"indicator":widget=="indicator","trend":widget=="value-trend" && signal.encoding.as_ref().is_some_and(|e|data.numeric_encodings.contains(e))});
                if let Some(previous) = members.insert(name.to_owned(), metric.clone())
                    && previous != metric
                {
                    return Err(fail!("incompatible member declarations within one kind"));
                }
            }
        }
        let mut members: Vec<_> = members.into_values().collect();
        members.sort_by_key(|m| {
            order
                .iter()
                .position(|n| Some(n.as_str()) == m["name"].as_str())
                .unwrap_or(usize::MAX)
        });
        let id = if kind.is_empty() {
            "unclassified/".to_owned()
        } else {
            format!("kind/{kind}")
        };
        let mut instances = Vec::new();
        for machine in machines {
            let device = kyubi_context::mapping_suggest::suggest_segment(&machine.id)
                .ok_or_else(|| fail!("machine path has no publishable name"))?;
            if !addresses.insert(device.clone()) {
                return Err(fail!("two machines share one published path"));
            }
            instances.push(json!({"label":machine.id,"device":device}));
        }
        kinds.push(
            json!({"id":id,"name":kind,"symbol":image,"members":members,"parts":parts,
            "first_device":instances[0]["device"], "instances":instances}),
        );
    }
    Ok(Value::Array(kinds))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn held_symbol_never_leaves_the_representation_layer() {
        let data: Representations = serde_json::from_str(include_str!(
            "../../../ontology/representations/ont-001/pack.json"
        ))
        .unwrap();
        for mut symbol in data.symbols.into_values() {
            assert!(symbol.image().is_some());
            symbol.status = "licence-hold".into();
            assert!(symbol.image().is_none());
        }
    }
}
