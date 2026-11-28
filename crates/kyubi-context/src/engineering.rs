//! A mapped point's engineering facts (unit, range, meaning) as neutral mapping-row
//! fields, so any destination package can label its values without reading packs.
use crate::ChannelMapping;
use crate::schema_pack::Engine;
use std::collections::BTreeMap;

/// The unit code: the UCUM code when given, else the unit as written.
pub const UNIT_CODE: &str = "unit_code";
/// How people write the unit, from the selected dictionary.
pub const UNIT_NAME: &str = "unit_name";
/// The complete optional range in the measure's unit, as one mapping part.
pub const ENGINEERING_RANGE: &str = "engineering_range";
/// The low end of the engineering range.
pub const RANGE_LOW: &str = "range_low";
/// The high end of the engineering range.
pub const RANGE_HIGH: &str = "range_high";
/// The measure's readable label and its meaning from the selected dictionary.
pub const MEANING: &str = "meaning";

/// The selected ontology role of a confirmed member.
pub const SEMANTIC_ROLE: &str = "semantic_role";

/// The fields `mapping` can state; a fact nobody confirmed is absent.
pub fn row_fields(engine: &Engine, mapping: &ChannelMapping) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let written = mapping.uom.as_ref().map(|u| u.as_str().to_owned());
    if let Some(code) = mapping.uom_ucum.clone().or_else(|| written.clone()) {
        let units = engine.dictionary.ontology.units();
        let display = [Some(&code), written.as_ref()]
            .into_iter()
            .flatten()
            .find_map(|c| units.iter().find(|u| &u.code == c))
            .map(|u| u.display.clone());
        if let Some(display) = display {
            out.insert(UNIT_NAME.into(), display);
        }
        out.insert(UNIT_CODE.into(), code);
    }
    if let Some(range) = &mapping.range {
        out.insert(
            ENGINEERING_RANGE.into(),
            serde_json::json!({"low": range.min(), "high": range.max()}).to_string(),
        );
        out.insert(RANGE_LOW.into(), range.min().to_string());
        out.insert(RANGE_HIGH.into(), range.max().to_string());
    }
    if let Some(measure) = &mapping.measure {
        if let Some(role) = engine
            .dictionary
            .ontology
            .properties()
            .iter()
            .find(|p| &p.name == measure)
            .and_then(|p| p.semantic_role.as_ref())
        {
            out.insert(SEMANTIC_ROLE.into(), role.clone());
        }
        let label = crate::mapping_suggest::readable_name(measure);
        let meaning = match engine.dictionary.descriptions.get(measure) {
            Some(text) => format!("{label}: {text}"),
            None => label,
        };
        out.insert(MEANING.into(), meaning);
    }
    out
}
