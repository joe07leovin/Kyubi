//! Native-to-portable discovery conversion. Address syntax and status codes
//! are interpreted here, never in mapping/application consumers.
use super::{BrowseReport, NodeAddress, SkipReason};
use kyubi_adapter_contract::adapter_capabilities::BrowseIssue;
use kyubi_adapter_contract::discovery::{BrowseSnapshot, BrowseVariable, EngineeringProperties};
use std::collections::HashMap;

/// Project an already captured read-only discovery snapshot without I/O.
pub fn discovery_projection(
    report: &BrowseReport,
    properties: &HashMap<NodeAddress, super::EngineeringProperties>,
) -> (BrowseSnapshot, HashMap<String, EngineeringProperties>) {
    let variables = report
        .variables
        .iter()
        .map(|variable| {
            let node = variable.node.to_string();
            BrowseVariable {
                names: Some(kyubi_adapter_contract::adapter_capabilities::SourceNames {
                    comment: variable.comment.clone(),
                    data_type: Some(variable.data_type.clone()),
                    unit: properties
                        .get(&variable.node)
                        .and_then(|p| p.unit.as_ref().map(ToString::to_string)),
                    origin: variable.path.split_last().map(|(_, p)| p.join("/")),
                    ..Default::default()
                }),
                name: super::tag_name(&node).into(),
                display_name: variable
                    .path
                    .last()
                    .cloned()
                    .unwrap_or_else(|| node.clone()),
                node,
                path: variable.path.clone(),
                parent_type: variable.parent_type.clone(),
                suggested: variable.suggested,
            }
        })
        .collect();
    let skipped = report
        .skipped
        .iter()
        .map(|skipped| BrowseIssue {
            resource: skipped.node.clone(),
            address: matches!(skipped.reason, SkipReason::AttributesUnreadable(_))
                .then(|| skipped.node.parse::<NodeAddress>().ok())
                .flatten()
                .map(|address| address.to_string()),
            reason: skipped.reason.to_string(),
        })
        .collect();
    let properties = properties
        .iter()
        .map(|(address, properties)| {
            (
                address.to_string(),
                EngineeringProperties {
                    unit: properties.unit.clone(),
                    range: properties.range,
                },
            )
        })
        .collect();
    (
        BrowseSnapshot {
            root: report.root.to_string(),
            variables,
            nodes_found: report.nodes_found,
            limits_reached: report
                .limits_reached
                .iter()
                .map(|limit| format!("{limit:?}"))
                .collect(),
            skipped,
        },
        properties,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_status_and_address_interpretation_stays_in_the_adapter() {
        use opcua::types::StatusCode;
        let node: NodeAddress = "nsu=urn:fixture;s=Tank.Level".parse().unwrap();
        let report = BrowseReport {
            root: "i=85".parse().unwrap(),
            variables: vec![super::super::BrowsedVariable {
                comment: Some("Source-authored level comment".into()),
                node: node.clone(),
                path: vec!["Tank".into(), "Level label".into()],
                parent_type: Some("TankType".into()),
                data_type: "Double".into(),
                value_rank: super::super::ValueRank::SCALAR,
                suggested: kyubi_core::PayloadEncoding::F64Be,
            }],
            nodes_found: 3,
            limits_reached: Vec::new(),
            skipped: vec![
                super::super::Skipped {
                    node: "nsu=urn:fixture;s=Restricted".into(),
                    reason: SkipReason::AttributesUnreadable(StatusCode::BadUserAccessDenied),
                },
                super::super::Skipped {
                    node: "ns=9;i=1".into(),
                    reason: SkipReason::BrowseFailed(StatusCode::BadUserAccessDenied),
                },
            ],
        };
        let (projected, _) = discovery_projection(&report, &HashMap::new());
        let metadata = projected.variables[0].names.as_ref().unwrap();
        assert_eq!(
            metadata.comment.as_deref(),
            Some("Source-authored level comment")
        );
        assert_eq!(metadata.data_type.as_deref(), Some("Double"));
        assert_eq!(metadata.unit, None);
        assert_eq!(metadata.sort, None);
        assert_eq!(projected.variables[0].name, "Tank.Level");
        assert_eq!(projected.variables[0].node, node.to_string());
        assert_eq!(projected.variables[0].display_name, "Level label");
        assert_eq!(
            projected.skipped[0].address.as_deref(),
            Some("nsu=urn:fixture;s=Restricted")
        );
        assert!(projected.skipped[0].reason.contains("BadUserAccessDenied"));
        assert!(projected.skipped[1].address.is_none());
    }
}
