//! Engineering properties of Variables: `EngineeringUnits` and `EURange` (ADR 0009, "Export").
//!
//! For each Variable, browses its `HasProperty` references for the two standard properties and
//! reads their values. Uses only `Browse`, `BrowseNext` (to release) and `Read`; never subscribes.
//! A property the server does not have, cannot read, or whose value is not the expected type is
//! left out: the export leaves that cell empty.

use std::collections::HashMap;
use std::time::Duration;

use opcua::types::{
    AttributeId, BrowseDescription, BrowseDirection, BrowseResultMask, DataValue, NodeClass,
    NodeId, ReadValueId, ReferenceTypeId, TimestampsToReturn, Variant,
};
use selvedge_core::{EngineeringRange, UnitOfMeasure};

use super::browse::{BrowseError, BrowseOptions};
use super::node::NodeAddress;
use super::session::ReadOnlySession;

/// What a Variable's properties say about its values.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EngineeringProperties {
    /// Its `EngineeringUnits` display name, if the server has one that fits a unit of measure.
    pub unit: Option<UnitOfMeasure>,
    /// Its `EURange`, if the server has one with `low <= high`.
    pub range: Option<EngineeringRange>,
}

/// Which property a node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Units,
    Range,
}

/// The property's browse name in namespace 0.
fn kind_of(name: &str) -> Option<Kind> {
    match name {
        "EngineeringUnits" => Some(Kind::Units),
        "EURange" => Some(Kind::Range),
        _ => None,
    }
}

/// Reads the properties of `nodes`. Every node is in the result; one without properties has
/// [`EngineeringProperties::default`].
pub async fn read_properties(
    session: &ReadOnlySession,
    nodes: &[NodeAddress],
    options: BrowseOptions,
) -> Result<HashMap<NodeAddress, EngineeringProperties>, BrowseError> {
    let namespaces = session.namespaces().await?;
    let mut result: HashMap<NodeAddress, EngineeringProperties> = nodes
        .iter()
        .map(|n| (n.clone(), EngineeringProperties::default()))
        .collect();
    // (variable, kind, property node)
    let mut properties: Vec<(&NodeAddress, Kind, NodeId)> = Vec::new();
    for batch in nodes.chunks(options.nodes_per_request.get()) {
        let mut ids = Vec::with_capacity(batch.len());
        for address in batch {
            ids.push(namespaces.node_id(address)?);
        }
        let request: Vec<BrowseDescription> = ids
            .into_iter()
            .map(|node_id| BrowseDescription {
                node_id,
                browse_direction: BrowseDirection::Forward,
                reference_type_id: ReferenceTypeId::HasProperty.into(),
                include_subtypes: false,
                node_class_mask: NodeClass::Variable as u32,
                result_mask: BrowseResultMask::BrowseName as u32,
            })
            .collect();
        let results = session
            .browse(&request, options.references_per_node.get())
            .await?;
        let mut points = Vec::new();
        for (address, browsed) in batch.iter().zip(results) {
            if browsed.status_code.is_bad() {
                continue;
            }
            for reference in browsed.references.into_iter().flatten() {
                if reference.browse_name.namespace_index != 0 {
                    continue;
                }
                if let Some(kind) = kind_of(reference.browse_name.name.as_ref()) {
                    properties.push((address, kind, reference.node_id.node_id));
                }
            }
            // A node has a handful of properties; release rather than page.
            if !browsed.continuation_point.is_null_or_empty() {
                points.push(browsed.continuation_point);
            }
        }
        if !points.is_empty() {
            session.browse_next(true, &points).await?;
        }
    }
    for batch in properties.chunks(options.nodes_per_request.get()) {
        let request: Vec<ReadValueId> = batch
            .iter()
            .map(|(_, _, node_id)| ReadValueId {
                node_id: node_id.clone(),
                attribute_id: AttributeId::Value as u32,
                ..Default::default()
            })
            .collect();
        let values = session
            .read(&request, TimestampsToReturn::Neither, Duration::ZERO)
            .await?;
        for ((address, kind, _), value) in batch.iter().zip(values) {
            let Some(entry) = result.get_mut(*address) else {
                continue;
            };
            match kind {
                Kind::Units => entry.unit = unit_of(&value),
                Kind::Range => entry.range = range_of(&value),
            }
        }
    }
    Ok(result)
}

/// The display name of an `EUInformation` value.
fn unit_of(value: &DataValue) -> Option<UnitOfMeasure> {
    if value.status.is_some_and(|s| s.is_bad()) {
        return None;
    }
    let Some(Variant::ExtensionObject(object)) = &value.value else {
        return None;
    };
    let info = object.inner_as::<opcua::types::EUInformation>()?;
    UnitOfMeasure::new(info.display_name.text.to_string().trim()).ok()
}

/// The ends of a `Range` value.
fn range_of(value: &DataValue) -> Option<EngineeringRange> {
    if value.status.is_some_and(|s| s.is_bad()) {
        return None;
    }
    let Some(Variant::ExtensionObject(object)) = &value.value else {
        return None;
    };
    let range = object.inner_as::<opcua::types::Range>()?;
    EngineeringRange::new(range.low, range.high).ok()
}

#[cfg(test)]
mod tests {
    use opcua::types::{EUInformation, ExtensionObject, LocalizedText, Range, StatusCode};

    use super::*;

    fn value(object: ExtensionObject) -> DataValue {
        DataValue::new_now(Variant::ExtensionObject(object))
    }

    fn units(text: &str) -> DataValue {
        value(ExtensionObject::new(EUInformation {
            display_name: LocalizedText::from(text),
            ..Default::default()
        }))
    }

    #[test]
    fn a_unit_is_the_display_name() {
        assert_eq!(unit_of(&units(" degC ")).unwrap().as_str(), "degC");
    }

    #[test]
    fn an_empty_or_overlong_unit_is_left_out() {
        assert_eq!(unit_of(&units("")), None);
        assert_eq!(unit_of(&units(&"x".repeat(33))), None);
    }

    #[test]
    fn a_range_has_its_two_ends() {
        let range = range_of(&value(ExtensionObject::new(Range {
            low: -10.0,
            high: 50.5,
        })))
        .unwrap();
        assert_eq!((range.min(), range.max()), (-10.0, 50.5));
    }

    #[test]
    fn a_backwards_or_infinite_range_is_left_out() {
        for (low, high) in [(5.0, 1.0), (0.0, f64::INFINITY), (f64::NAN, 1.0)] {
            let object = ExtensionObject::new(Range { low, high });
            assert_eq!(range_of(&value(object)), None, "{low} {high}");
        }
    }

    #[test]
    fn the_wrong_type_or_a_bad_status_is_left_out() {
        assert_eq!(range_of(&units("bar")), None);
        assert_eq!(unit_of(&DataValue::new_now(1.0_f64)), None);
        let mut bad = units("bar");
        bad.status = Some(StatusCode::BadNodeIdUnknown);
        assert_eq!(unit_of(&bad), None);
    }

    #[test]
    fn only_the_two_standard_properties_are_wanted() {
        assert_eq!(kind_of("EURange"), Some(Kind::Range));
        assert_eq!(kind_of("EngineeringUnits"), Some(Kind::Units));
        assert_eq!(kind_of("InstrumentRange"), None);
    }
}
