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
    site_image: Option<SiteImage>,
    style_class: Option<String>,
    #[serde(default)]
    first: Vec<String>,
    #[serde(default)]
    parts: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteImage {
    path: String,
    licence: String,
    status: String,
}

impl SiteImage {
    fn source(
        &self,
        extensions: &BTreeSet<String>,
        allowed: &BTreeSet<String>,
        prefix: &str,
    ) -> Option<&str> {
        if !prefix.starts_with('/')
            || prefix.starts_with("//")
            || !prefix.ends_with('/')
            || prefix.split('/').any(|s| s == ".." || s == ".")
        {
            return None;
        }
        let path = self.path.strip_prefix(prefix)?;
        let safe_path = path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        });
        (safe_path
            && allowed.contains(&self.status)
            && !self.licence.trim().is_empty()
            && extensions
                .iter()
                .any(|ext| !ext.is_empty() && path.ends_with(ext)))
        .then_some(self.path.as_str())
    }
}

#[derive(Deserialize)]
struct Symbol {
    status: String,
    licence: String,
    sha256: String,
    uri: String,
}

impl Symbol {
    fn image(&self, allowed: &BTreeSet<String>) -> Option<&str> {
        (allowed.contains(&self.status)
            && !self.licence.is_empty()
            && self.sha256.len() == 64
            && self.uri.starts_with("data:image/svg+xml;base64,"))
        .then_some(self.uri.as_str())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    indicator_flag: String,
    allowed_symbol_states: BTreeSet<String>,
    unclassified_id: String,
    kind_id_prefix: String,
    site_image_prefix: String,
    fallback_role: String,
    fallback_symbol: Option<String>,
    boolean_role: String,
    boolean_encodings: BTreeSet<String>,
    preserve_boolean_meanings: BTreeSet<String>,
    indicator_widgets: BTreeSet<String>,
    trend_widgets: BTreeSet<String>,
    site_image_extensions: BTreeSet<String>,
}

/// Display precision comes from the selected site representation, shared by all outputs.
#[derive(Default, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReadingFormat {
    default_digits: u8,
    by_meaning: BTreeMap<String, u8>,
    by_unit: BTreeMap<String, u8>,
    #[serde(default)]
    states: BTreeMap<String, BTreeMap<String, [String; 2]>>,
    #[serde(default)]
    fill_member: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct SignalDisplayFields<'a> {
    measure: Option<&'a str>,
    leaf: &'a str,
    low: Option<f64>,
    high: Option<f64>,
}

impl ReadingFormat {
    pub(crate) fn signals(&self, machines: &mut [Value]) -> Result<(), Error> {
        for machine in machines {
            let kind = machine["kind"].as_str().unwrap_or_default();
            let states = self.states.get(kind);
            let fill = self.fill_member.get(kind);
            if let Some(signals) = machine["signals"].as_array_mut() {
                for signal in signals {
                    let fields = SignalDisplayFields::deserialize(&*signal)
                        .map_err(|e| fail!("invalid generated signal: {e}"))?;
                    let meaning = fields.measure.unwrap_or(fields.leaf);
                    let labels = states.and_then(|members| members.get(meaning));
                    let ranged = fields.low.zip(fields.high).is_some_and(|(lo, hi)| lo < hi);
                    let draws_fill = ranged && fill.is_some_and(|member| member == meaning);
                    signal["has_state_words"] = json!(labels.is_some());
                    signal["show_value"] = json!(labels.is_none());
                    if let Some([off, on]) = labels {
                        signal["state_off"] = json!(off);
                        signal["state_on"] = json!(on);
                    }
                    signal["draws_fill"] = json!(draws_fill);
                }
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
pub(crate) struct Representations {
    #[serde(default)]
    pub(crate) reading_format: ReadingFormat,
    policy: Policy,
    kinds: BTreeMap<String, Faceplate>,
    meanings: BTreeMap<String, String>,
    widgets: BTreeMap<String, String>,
    numeric_encodings: BTreeSet<String>,
    symbols: BTreeMap<String, Symbol>,
}

pub(crate) fn load(model: &Views, limits: Limits) -> Result<Representations, Error> {
    let folder = model
        .representation_folder
        .as_ref()
        .ok_or_else(|| fail!("selected site ontology has no representation folder"))?;
    let path = folder.join("pack.json");
    let cap = std::num::NonZeroUsize::new(limits.file_bytes)
        .ok_or_else(|| fail!("file_bytes is zero"))?;
    let bytes = kyubi_fs::read_bounded(&path, cap)
        .map_err(|e| fail!("cannot read representation pack {}: {e}", path.display()))?;
    let data: Representations = serde_json::from_slice(&bytes)
        .map_err(|e| fail!("invalid representation pack {}: {e}", path.display()))?;
    let format = &data.reading_format;
    if format.default_digits > 8
        || format
            .by_meaning
            .values()
            .chain(format.by_unit.values())
            .any(|digits| *digits > 8)
    {
        return Err(fail!("display precision exceeds eight decimal places"));
    }
    Ok(data)
}

pub(crate) fn project(
    model: &Views,
    data: &Representations,
    overrides: &BTreeMap<String, Faceplate>,
    limits: Limits,
) -> Result<Value, Error> {
    let policy = &data.policy;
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
        let mut image = None;
        let mut style_class = None;
        let mut seen = BTreeSet::new();
        let mut ancestor = Some(kind);
        while let Some(name) = ancestor {
            if !seen.insert(name) {
                return Err(fail!("cycle in faceplate ancestry"));
            }
            let base = data.kinds.get(name);
            for rule in overrides.get(name).into_iter().chain(base) {
                if image.is_none() {
                    if let Some(site_image) = &rule.site_image {
                        image = Some(site_image.source(
                            &policy.site_image_extensions,
                            &policy.allowed_symbol_states,
                            &policy.site_image_prefix,
                        ));
                    } else if let Some(id) = &rule.symbol {
                        image = Some(
                            data.symbols
                                .get(id)
                                .and_then(|s| s.image(&policy.allowed_symbol_states)),
                        );
                    }
                }
                if let Some(class) = &rule.style_class
                    && style_class.is_none()
                {
                    if class.len() > limits.name_chars
                        || !class.split('/').all(|part| {
                            !part.is_empty()
                                && part
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                        })
                    {
                        return Err(fail!("invalid Perspective style class"));
                    }
                    style_class = Some(class);
                }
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
                .or_else(|| overrides.get(name).and_then(|r| r.parent.as_ref()))
                .or_else(|| base.and_then(|r| r.parent.as_ref()))
                .map(String::as_str);
        }
        let known = seen
            .iter()
            .any(|name| data.kinds.contains_key(*name) || overrides.contains_key(*name));
        let image = image.flatten().or_else(|| {
            data.symbols
                .get(policy.fallback_symbol.as_ref()?)
                .and_then(|s| s.image(&policy.allowed_symbol_states))
        });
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
                    .unwrap_or(&policy.fallback_role);
                let role = if !known {
                    policy.fallback_role.as_str()
                } else if signal
                    .encoding
                    .as_ref()
                    .is_some_and(|e| policy.boolean_encodings.contains(e))
                    && !policy.preserve_boolean_meanings.contains(meaning)
                {
                    policy.boolean_role.as_str()
                } else {
                    meaning
                };
                let widget = data
                    .widgets
                    .get(role)
                    .ok_or_else(|| fail!("missing widget for {role}"))?;
                let metric = json!({"name":name, "encoding":signal.encoding, "meaning":meaning,
                    "widget":widget,(policy.indicator_flag.as_str()):policy.indicator_widgets.contains(widget),"trend":policy.trend_widgets.contains(widget) && signal.encoding.as_ref().is_some_and(|e|data.numeric_encodings.contains(e))});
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
            policy.unclassified_id.clone()
        } else {
            format!("{}{kind}", policy.kind_id_prefix)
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
            json!({"id":id,"name":kind,"symbol":image,"members":members,"parts":parts,"style_class":style_class,
            "first_device":instances[0]["device"], "instances":instances}),
        );
    }
    Ok(Value::Array(kinds))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn site_image_requires_clearance_and_a_local_image_resource() {
        let extensions = BTreeSet::from([".testimage".to_string()]);
        let mut image = SiteImage {
            path: "/test-assets/proof/symbol.testimage".into(),
            licence: "site-owned".into(),
            status: "held-test".into(),
        };
        assert_eq!(
            image.source(
                &extensions,
                &BTreeSet::from(["usable-test".into()]),
                "/test-assets/"
            ),
            None
        );
        image.status = "usable-test".into();
        assert_eq!(
            image.source(
                &extensions,
                &BTreeSet::from(["usable-test".into()]),
                "/test-assets/"
            ),
            Some(image.path.as_str())
        );
        image.path = "/test-assets/../unreviewed.testimage".into();
        assert_eq!(
            image.source(
                &extensions,
                &BTreeSet::from(["usable-test".into()]),
                "/test-assets/"
            ),
            None
        );
    }

    #[test]
    fn held_symbol_never_leaves_the_representation_layer() {
        let mut symbol = Symbol {
            status: "usable-test".into(),
            licence: "public domain".into(),
            sha256: "a".repeat(64),
            uri: "data:image/svg+xml;base64,QQ==".into(),
        };
        assert!(
            symbol
                .image(&BTreeSet::from(["usable-test".into()]))
                .is_some()
        );
        symbol.status = "held-test".into();
        assert!(
            symbol
                .image(&BTreeSet::from(["usable-test".into()]))
                .is_none()
        );
    }
}
