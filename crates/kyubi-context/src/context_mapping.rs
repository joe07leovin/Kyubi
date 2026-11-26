//! Transaction-wide mapping checks driven by one captured schema engine.
use crate::schema_pack::Engine;
use crate::{
    ChannelMapping, EngineeringRange, MappingProblem, MappingProblemKind, RawMappingRow,
    UnitOfMeasure,
};
use kyubi_context_contract::context::ContextResolver;
use kyubi_core::SourceChannel;
use std::collections::{BTreeMap, BTreeSet};

/// Validate every requested row before admitting any mapping.
pub fn check(
    engine: &Engine,
    configured: &[SourceChannel],
    rows: &[RawMappingRow],
) -> Result<Vec<ChannelMapping>, Vec<MappingProblem>> {
    let selected = |name: &str| engine.columns().any(|column| column.name == name);
    let mut problems = Vec::new();
    let mut output = Vec::new();
    let mut channels = BTreeMap::new();
    let mut paths = BTreeMap::new();
    let mut roles = BTreeMap::new();
    let mut classes = BTreeMap::<String, (usize, String)>::new();
    for row in rows {
        let before = problems.len();
        let mut problem = |field: &str, reason: String| {
            problems.push(MappingProblem {
                row: row.row,
                device: row.device.clone(),
                address: row.address.clone(),
                kind: MappingProblemKind::Context {
                    field: field.into(),
                    reason,
                },
            })
        };
        let channel = configured
            .iter()
            .find(|c| c.device.as_str() == row.device && c.address.as_str() == row.address);
        if channel.is_none() {
            problem("address", "channel is not configured".into());
        }
        if let Some(first) = channels.insert((&row.device, &row.address), row.row) {
            problem("address", format!("channel already mapped on row {first}"));
        }
        let mut fields = engine.defaults().clone();
        let mut missing = BTreeSet::new();
        let mut checked_fields = BTreeSet::new();
        for c in engine.columns() {
            if !checked_fields.insert(&c.name) {
                continue;
            }
            let value = row.cell(&c.name);
            if !value.is_empty() {
                fields.insert(c.name.clone(), value.into());
            }
            if (c.required_always || c.required_for.iter().any(|id| engine.active.contains(id)))
                && fields.get(&c.name).is_none_or(|s| s.is_empty())
            {
                missing.insert(c.name.clone());
                problem(&c.name, "required value is empty".into());
            }
            if c.kind == "Number"
                && !value.is_empty()
                && !value.parse::<f64>().is_ok_and(|n| n.is_finite())
            {
                problem(&c.name, "expected a finite number".into());
            }
        }
        // Level and role fields may be defaults rather than visible columns.
        for l in engine.pack.levels.as_deref().unwrap_or_default() {
            let key = l.field.as_ref().unwrap_or(&l.id);
            let value = row.cell(key);
            if !value.is_empty() {
                fields.insert(key.clone(), value.into());
            }
        }
        if let Some(key) = &engine.pack.role_field {
            fields.insert(key.clone(), row.cell(key).into());
        }
        fields.insert("device".into(), row.device.clone());
        let context = match engine.resolve(&fields, &row.address) {
            Ok(context) => Some(context),
            Err(e) => {
                if !missing.contains(&e.field) {
                    problem(&e.field, e.reason);
                }
                None
            }
        };
        if let Some(context) = &context {
            // With no schema, the source device still qualifies a raw address's identity.
            let key = match &context.path {
                kyubi_context_contract::context::Path::Raw(address) => {
                    format!("{}:{address}", row.device)
                }
                kyubi_context_contract::context::Path::Levels(_) => context.path.to_string(),
            };
            if let Some(first) = paths.insert(key, row.row) {
                problem("path", format!("path already assigned on row {first}"));
            }
            if let Some(role) = &context.role
                && let Some(group) = &engine.pack.batch_at
            {
                let key = context
                    .path
                    .components()
                    .iter()
                    .take_while(|c| &c.id != group)
                    .chain(context.path.components().iter().find(|c| &c.id == group))
                    .map(|c| c.segment.as_str())
                    .collect::<Vec<_>>()
                    .join("/");
                if let Some(first) = roles.insert((key, role.clone()), row.row) {
                    problem(
                        "role",
                        format!("group already has this role on row {first}"),
                    );
                }
            }
            if let Some(owner) = &context.owner
                && !context.path.components().is_empty()
                && selected("equipment_class")
                && !row.equipment_class.is_empty()
            {
                let class = row.equipment_class.trim().to_lowercase();
                if let Some((first, prior)) = classes.get(owner) {
                    if prior != &class {
                        problem(
                            "equipment_class",
                            format!("owner class conflicts with row {first}"),
                        );
                    }
                } else {
                    classes.insert(owner.clone(), (row.row, class));
                }
            }
        }
        let uom = if !selected("uom") || row.uom.is_empty() {
            None
        } else {
            match UnitOfMeasure::new(row.uom.clone()) {
                Ok(u) => Some(u),
                Err(_) => {
                    problem("uom", "invalid unit text".into());
                    None
                }
            }
        };
        let range = if (!selected("min") && !selected("max"))
            || (row.min.is_empty() && row.max.is_empty())
        {
            None
        } else if engine.columns().any(|column| {
            ["min", "max"].contains(&column.name.as_str())
                && column.kind == "Number"
                && !row.cell(&column.name).is_empty()
                && !row
                    .cell(&column.name)
                    .parse::<f64>()
                    .is_ok_and(f64::is_finite)
        }) {
            // The typed column check already names the invalid endpoint precisely.
            None
        } else {
            match (row.min.parse::<f64>(), row.max.parse::<f64>()) {
                (Ok(low), Ok(high)) => match EngineeringRange::new(low, high) {
                    Ok(range) => Some(range),
                    Err(_) => {
                        problem(
                            "range",
                            if low > high {
                                format!("min {low} is above max {high}.")
                            } else {
                                "range must be finite".into()
                            },
                        );
                        None
                    }
                },
                _ => {
                    problem("range", "supply both numeric endpoints".into());
                    None
                }
            }
        };
        if selected("uom_ucum")
            && !row.uom_ucum.is_empty()
            && !kyubi_core::ucum_well_formed(&row.uom_ucum)
        {
            problem("uom_ucum", "malformed unit expression".into());
        }
        if problems.len() == before
            && let (Some(channel), Some(context)) = (channel, context)
        {
            output.push(ChannelMapping {
                device: channel.device.clone(),
                address: channel.address.clone(),
                path: Some(context),
                display_name: None,
                uom,
                uom_ucum: (selected("uom_ucum") && !row.uom_ucum.is_empty())
                    .then(|| row.uom_ucum.clone()),
                range,
                measure: {
                    let certain = fields
                        .keys()
                        .filter(|k| !row.is_guess(k))
                        .cloned()
                        .collect();
                    engine.point(&fields, &certain).measure.value().cloned()
                },
            });
        }
    }
    if problems.is_empty() {
        Ok(output)
    } else {
        Err(problems)
    }
}

/// A relation between two machines a person confirmed ("feeds"): the pack's link id and each
/// machine by its path in the model, as (level, segment) pairs from the outermost level.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmedLink {
    /// The pack's link id.
    pub relation: String,
    /// The first machine.
    pub from: Vec<(String, String)>,
    /// The second machine.
    pub to: Vec<(String, String)>,
}

/// The identity a node of the model has in a snapshot (an asset's id), from its path.
pub fn node_identity(levels: &[(String, String)]) -> String {
    kyubi_context_contract::context_rows::identity(
        levels.iter().flat_map(|(l, s)| [l.as_str(), s.as_str()]),
    )
}

/// Project only approved rows, placed where they were confirmed; absent or guessed meanings
/// (measure, unit) are retained as unknown.
/// The mapping checker and injected resolver remain the sole owners of schema semantics.
pub fn snapshot(
    engine: &Engine,
    configured: &[SourceChannel],
    rows: &[RawMappingRow],
    version: String,
    valid_from: i64,
) -> Result<kyubi_context_contract::context_rows::Snapshot, String> {
    snapshot_with_links(engine, configured, rows, &[], version, valid_from)
}

/// The same, with the relations people confirmed between machines, each a row of its link's
/// relation shape. A link whose kind the packs no longer declare, or whose machine has no
/// confirmed signal in this snapshot, is left out (it comes back with them).
pub fn snapshot_with_links(
    engine: &Engine,
    configured: &[SourceChannel],
    rows: &[RawMappingRow],
    links: &[ConfirmedLink],
    version: String,
    valid_from: i64,
) -> Result<kyubi_context_contract::context_rows::Snapshot, String> {
    use kyubi_context_contract::context_rows::{Snapshot, Thing, identity};
    let confirmed: Vec<_> = rows
        .iter()
        .filter(|r| {
            crate::mapping_rules::MappingStatus::parse(&r.status)
                == Some(crate::mapping_rules::MappingStatus::Confirmed)
        })
        .cloned()
        .collect();
    let prohibited: Vec<_> =
        crate::mapping_evidence::check_equipment_rules(&engine.dictionary.ontology, &confirmed)
            .into_iter()
            .filter(|finding| {
                finding.kind == crate::mapping_evidence::EquipmentRuleKind::PresentCannotHave
            })
            .collect();
    if !prohibited.is_empty() {
        return Err(format!(
            "Confirmed context violates dictionary constraints: {prohibited:?}"
        ));
    }
    let checked = check(engine, configured, &confirmed)
        .map_err(|e| format!("Invalid confirmed context: {e:?}"))?;
    let by_channel: BTreeMap<_, _> = configured
        .iter()
        .map(|c| ((c.device.as_str(), c.address.as_str()), c))
        .collect();
    let mut snapshot = Snapshot::new(version, valid_from);
    snapshot.schema = engine.shape();
    for (row, mapping) in confirmed.iter().zip(checked) {
        let fields: BTreeMap<_, _> = engine
            .columns()
            .filter(|c| !row.cell(&c.name).is_empty())
            .map(|c| (c.name.clone(), row.cell(&c.name).to_owned()))
            .collect();
        let certain = fields
            .keys()
            .filter(|k| !row.is_guess(k))
            .cloned()
            .collect();
        // Where the tag sits is what a person confirmed with the row (placing it in Site › Tags,
        // confirming its name, or a workbook Yes), proposed or typed: the row is in the model. A
        // meaning still as Kyubi guessed it (measure, unit) stays unknown below.
        let meaning = engine.point(&fields, &certain);
        let Some(context) = mapping.path else {
            continue;
        };
        let channel = by_channel
            .get(&(row.device.as_str(), row.address.as_str()))
            .ok_or("Missing context channel")?;
        let unit = (!row.is_guess("uom_ucum"))
            .then(|| mapping.uom_ucum.clone())
            .flatten()
            .or_else(|| {
                (!row.is_guess("uom"))
                    .then(|| mapping.uom.as_ref().map(|v| v.as_str().to_owned()))
                    .flatten()
            });
        let confirmed_fields = fields
            .into_iter()
            .filter(|(key, _)| !row.is_guess(key))
            .collect();
        crate::shape::add(
            &mut snapshot,
            &engine.pack.projection,
            &channel.id().to_string(),
            &context,
            &meaning,
            unit,
            &confirmed_fields,
        )?;
    }
    let declared = engine.links();
    for link in links {
        let Some(kind) = declared.get(&link.relation) else {
            continue;
        };
        let Some(definition) = snapshot.schema.get(&kind.shape).cloned() else {
            continue;
        };
        let [first, second] = definition.endpoints.as_slice() else {
            continue;
        };
        let Some(target) = definition.references.get(first) else {
            continue;
        };
        let (from, to) = (node_identity(&link.from), node_identity(&link.to));
        let present = |id: &str| {
            snapshot
                .things
                .iter()
                .any(|t| &t.entity == target && t.id == id)
        };
        if from == to || !present(&from) || !present(&to) {
            continue;
        }
        let mut fields: BTreeMap<String, Option<String>> = definition
            .attributes
            .keys()
            .map(|k| (k.clone(), None))
            .collect();
        fields.insert(first.clone(), Some(from.clone()));
        fields.insert(second.clone(), Some(to.clone()));
        let id = identity([link.relation.as_str(), from.as_str(), to.as_str()]);
        if let Err(at) = snapshot
            .things
            .binary_search_by(|t| (&t.entity, &t.id).cmp(&(&kind.shape, &id)))
        {
            snapshot.things.insert(
                at,
                Thing {
                    entity: kind.shape.clone(),
                    id,
                    fields,
                },
            );
        }
    }
    snapshot.validate().map_err(|error| error.to_string())?;
    Ok(snapshot)
}
