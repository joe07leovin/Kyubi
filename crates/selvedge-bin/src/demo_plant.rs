//! The demo plant (`mapping export --demo-plant`): a small, realistic set of PLC tags in mixed
//! naming styles, so the mapping workbook can be tried, and tested, without a PLC.
//!
//! It stands in for what a browse of a device returns, and nothing else: the export treats it
//! exactly like a real browse. The tags are what a salts plant might have:
//!
//! * **Structured folders with ISA-5.1 instrument tags** under area, unit and tank
//!   (`Salts Area / U200 / TK-201 / LT-201`).
//! * **A pump in the dotted style** (`P-205.Speed`, `P-205.Discharge Pressure`).
//! * **A reactor in the flat underscore style** (`R103_TEMP`, `R103_PRESS`) with no folders.
//! * **A flat list of ISA-5.1 instruments** (`FT-110`, `PSH-300`).
//! * **One batch unit** (`U300`) with a batch id, a recipe and a phase tag.
//! * **Tags nobody can name** (`Plant_Spare_01`, `Diag.Counter`), which stay blank.

use std::collections::HashMap;

use selvedge_connectors::opcua::{
    BrowseReport, BrowsedVariable, EngineeringProperties, NodeAddress, ValueRank,
};
use selvedge_core::{EngineeringRange, PayloadEncoding, UnitOfMeasure};

/// The id the demo plant's rows carry as their device.
pub const DEVICE: &str = "demo-plant";

const NAMESPACE: &str = "urn:demo:plant/";

/// One demo tag: browse names, its data type, unit and range.
struct Tag {
    path: &'static [&'static str],
    data_type: &'static str,
    unit: Option<&'static str>,
    range: Option<(f64, f64)>,
    /// The name of the parent's `HasTypeDefinition`, where a server would say one.
    parent_type: Option<&'static str>,
}

const fn analog(
    path: &'static [&'static str],
    unit: &'static str,
    range: (f64, f64),
    parent_type: Option<&'static str>,
) -> Tag {
    Tag {
        path,
        data_type: "Double",
        unit: Some(unit),
        range: Some(range),
        parent_type,
    }
}

const fn plain(path: &'static [&'static str], data_type: &'static str) -> Tag {
    Tag {
        path,
        data_type,
        unit: None,
        range: None,
        parent_type: None,
    }
}

const TAGS: &[Tag] = &[
    // Structured, with instrument tags.
    analog(
        &["Salts Area", "U200", "TK-201", "LT-201"],
        "m",
        (0.0, 5.0),
        Some("TankType"),
    ),
    analog(
        &["Salts Area", "U200", "TK-201", "TT-201"],
        "degC",
        (0.0, 120.0),
        Some("TankType"),
    ),
    plain(
        &["Salts Area", "U200", "TK-201", "Agitator Running"],
        "Boolean",
    ),
    analog(
        &["Salts Area", "U200", "TK-202", "LT-202"],
        "m",
        (0.0, 5.0),
        Some("TankType"),
    ),
    // A pump, dotted.
    analog(
        &["Salts Area", "U200", "P-205", "Speed"],
        "rpm",
        (0.0, 3000.0),
        Some("PumpType"),
    ),
    analog(
        &["Salts Area", "U200", "P-205", "Discharge Pressure"],
        "bar",
        (0.0, 16.0),
        Some("PumpType"),
    ),
    plain(&["Salts Area", "U200", "P-205", "Running"], "Boolean"),
    // A reactor, flat underscore names with no folders.
    analog(&["Reactors", "R103_TEMP"], "degC", (0.0, 250.0), None),
    analog(&["Reactors", "R103_PRESS"], "bar", (0.0, 10.0), None),
    analog(&["Reactors", "R103_AGIT_SPEED"], "rpm", (0.0, 400.0), None),
    // Flat ISA-5.1 instruments.
    analog(&["Instruments", "FT-110"], "m3/h", (0.0, 60.0), None),
    plain(&["Instruments", "FIC-210"], "Double"),
    plain(&["Instruments", "PSH-300"], "Boolean"),
    // One batch unit.
    plain(&["Batch", "U300", "BatchId"], "String"),
    plain(&["Batch", "U300", "RecipeName"], "String"),
    plain(&["Batch", "U300", "CurrentPhase"], "String"),
    // Nobody can name these.
    plain(&["Plant_Spare_01"], "UInt16"),
    plain(&["Diag", "Counter"], "UInt32"),
];

fn encoding(data_type: &str) -> PayloadEncoding {
    match data_type {
        "Double" => PayloadEncoding::F64Be,
        "Boolean" => PayloadEncoding::Bool,
        "String" => PayloadEncoding::Utf8,
        "UInt16" => PayloadEncoding::U16Be,
        _ => PayloadEncoding::U32Be,
    }
}

/// What a browse of the demo plant returns: the variables, and their engineering units and ranges.
pub fn browse() -> anyhow::Result<(BrowseReport, HashMap<NodeAddress, EngineeringProperties>)> {
    let mut variables = Vec::new();
    let mut properties = HashMap::new();
    for tag in TAGS {
        // A node's identifier is its dotted browse path, as a PLC with string ids has it.
        let id = tag.path.join(".");
        let node = format!("nsu={NAMESPACE};s={id}")
            .parse::<NodeAddress>()
            .map_err(|e| anyhow::anyhow!("demo tag {id}: {e}"))?;
        if let (Some(unit), Some((low, high))) = (tag.unit, tag.range) {
            properties.insert(
                node.clone(),
                EngineeringProperties {
                    unit: UnitOfMeasure::new(unit).ok(),
                    range: EngineeringRange::new(low, high).ok(),
                },
            );
        }
        variables.push(BrowsedVariable {
            node,
            path: tag.path.iter().map(|s| (*s).to_owned()).collect(),
            parent_type: tag.parent_type.map(str::to_owned),
            data_type: tag.data_type.to_owned(),
            value_rank: ValueRank::SCALAR,
            suggested: encoding(tag.data_type),
        });
    }
    let root = format!("nsu={NAMESPACE};s=Plant")
        .parse::<NodeAddress>()
        .map_err(|e| anyhow::anyhow!("demo root: {e}"))?;
    let nodes_found = variables.len();
    Ok((
        BrowseReport {
            root,
            variables,
            nodes_found,
            limits_reached: Vec::new(),
            skipped: Vec::new(),
        },
        properties,
    ))
}
