//! The Sparkplug session's half of the CLR's template form (hole 60, B8 and B9): the template
//! model the CLR writer built from a sealed context set (`kyubi_clr::output::TemplateModel`:
//! definitions, instances, members, engineering properties and each point's birth metric with no
//! record yet) as the codec's metrics. Only datatype names become the codec's datatypes here (its
//! one table, through [`crate::sparkplug_metrics`]); every name, version and property is the
//! writer's. Framing, births, aliases and `seq` stay with the session (kokonoe_sparkplug).
use kyubi_clr::output::{TemplateInstance, TemplateKind, TemplateMember, TemplateModel};
use kyubi_sparkplug::{DataType, Metric, MetricValue, Property, TemplateValue};

use crate::sparkplug_metrics::{converted, datatype, properties};

/// The definition metric of `kind` in an NBIRTH: its members with no value, each with the
/// engineering properties every thing of the kind agrees on.
///
/// # Errors
/// A member names a datatype or carries a property this codec does not write.
pub(crate) fn definition(kind: &TemplateKind, timestamp: Option<u64>) -> Result<Metric, String> {
    let metrics = kind
        .members()
        .values()
        .map(|member| {
            Ok(Metric {
                name: Some(member.name().to_owned()),
                alias: None,
                timestamp: None,
                datatype: datatype(member.datatype())?,
                is_historical: false,
                value: None,
                properties: properties(member.properties())?,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(Metric {
        name: Some(kind.definition().to_owned()),
        alias: None,
        timestamp,
        datatype: DataType::Template,
        is_historical: false,
        value: Some(MetricValue::Template(TemplateValue {
            version: Some(kind.version().to_owned()),
            template_ref: None,
            is_definition: true,
            metrics,
        })),
        properties: Vec::new(),
    })
}

/// The instance metric of `instance` holding `members`: named in a birth, by alias alone in data.
pub(crate) fn instance(
    instance: &TemplateInstance,
    timestamp: Option<u64>,
    birth: bool,
    is_historical: bool,
    members: Vec<Metric>,
) -> Metric {
    Metric {
        name: birth.then(|| instance.name().to_owned()),
        alias: Some(instance.alias()),
        timestamp,
        datatype: DataType::Template,
        is_historical,
        value: Some(MetricValue::Template(TemplateValue {
            version: Some(instance.version().to_owned()),
            template_ref: Some(instance.kind().to_owned()),
            is_definition: false,
            metrics: members,
        })),
        properties: Vec::new(),
    }
}

/// An instance member's own engineering properties, as the codec's.
///
/// # Errors
/// A property names a datatype this codec does not write, or holds what it cannot carry.
pub(crate) fn member_properties(member: &TemplateMember) -> Result<Vec<Property>, String> {
    properties(member.properties())
}

/// The birth metric of point `id` while it has no record yet: none when the model has none for it.
///
/// # Errors
/// The metric names no datatype, or one this codec does not write.
pub(crate) fn unrecorded(model: &TemplateModel, id: &str) -> Option<Result<Metric, String>> {
    let metric = model.unrecorded(id)?;
    Some(
        metric
            .datatype()
            .ok_or_else(|| format!("point {id}'s birth metric names no datatype"))
            .and_then(datatype)
            .and_then(|written| converted(metric, written)),
    )
}
