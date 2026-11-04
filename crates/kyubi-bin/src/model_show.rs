//! `kyubi model show`: the plant tree of the current mapping: site, area, unit, equipment
//! (with its machine type) and its signals (measure, unit, range); tags that are not mapped are
//! summarised.

use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::Path;

use kyubi_core::SourceChannel;
use kyubi_core::mapping_asset::AssetKey;
use kyubi_core::mapping_rules::RawMappingRow;
use kyubi_core::ports::{WorkspaceReference, WorkspaceReferenceEntry};
use serde_json::json;
use termtree::Tree;

use crate::cli::ModelShowArgs;
use crate::mapping_view::Stored;
use crate::style::{self, Stream, Tone};

/// One signal of a piece of equipment.
struct Signal {
    device: String,
    name: String,
    measure: String,
    uom: String,
    min: String,
    max: String,
}

impl Signal {
    fn of(row: &RawMappingRow) -> Self {
        Self {
            device: row.device.clone(),
            name: row.signal.clone(),
            measure: row.signal_property.clone(),
            uom: row.uom.clone(),
            min: row.min.clone(),
            max: row.max.clone(),
        }
    }

    /// `measure, unit, min–max`, the parts that are known.
    fn details(&self) -> String {
        let mut parts = Vec::new();
        if !self.measure.is_empty() {
            parts.push(self.measure.clone());
        }
        if !self.uom.is_empty() {
            parts.push(self.uom.clone());
        }
        match (self.min.is_empty(), self.max.is_empty()) {
            (false, false) => parts.push(format!("{}–{}", self.min, self.max)),
            (false, true) => parts.push(format!("min {}", self.min)),
            (true, false) => parts.push(format!("max {}", self.max)),
            (true, true) => {}
        }
        parts.join(", ")
    }
}

pub(crate) fn reference(config: &Path) -> anyhow::Result<WorkspaceReference> {
    let channels = crate::workspace::load(config)?;
    let stored = crate::mapping_view::load(config)?;
    let configured = crate::mapping_import::configured_channels(&channels, false)?;
    let model = Model::build(&stored, &configured, None);
    let mut entries = Vec::new();
    for (site, areas) in &model.sites {
        for (area, units) in areas {
            for (unit, equipment) in units {
                for (name, (class, signals)) in equipment {
                    let mut details = vec![format!(
                        "Class: {}",
                        if class.is_empty() {
                            "Unspecified"
                        } else {
                            class
                        }
                    )];
                    details.extend(signals.iter().map(|signal| {
                        format!("{} | {} | {}", signal.name, signal.device, signal.details())
                    }));
                    entries.push(WorkspaceReferenceEntry {
                        label: format!("{site} / {area} / {unit} / {name}"),
                        class: (!class.is_empty()).then(|| class.clone()),
                        details,
                    });
                }
            }
        }
    }
    Ok(WorkspaceReference {
        summary: format!(
            "Applied mapping | {} equipment | {} unmapped tags",
            entries.len(),
            model.unmapped()
        ),
        entries,
    })
}

/// `equipment → (machine type, signals)`, per unit. Names are normalised (`AssetKey`), so
/// spellings of one asset are one entry; the machine type is the first one a row gives.
type Equipment = BTreeMap<String, (String, Vec<Signal>)>;

/// The tree of the mapped tags and the count of those that are not.
struct Model {
    sites: BTreeMap<String, BTreeMap<String, BTreeMap<String, Equipment>>>,
    declined: usize,
    not_sure: usize,
    not_in_mapping: usize,
}

impl Model {
    /// `classes` limits the tree to equipment of these machine types (all if `None`).
    fn build(
        stored: &Stored,
        configured: &[SourceChannel],
        classes: Option<&HashSet<&str>>,
    ) -> Self {
        let mut sites: BTreeMap<String, BTreeMap<String, BTreeMap<String, Equipment>>> =
            BTreeMap::new();
        let mut mapped = 0;
        for row in stored.mapped() {
            mapped += 1;
            if classes.is_some_and(|c| !c.contains(row.equipment_class.as_str())) {
                continue;
            }
            let key = AssetKey::new(&row.site, &row.area, &row.unit, &row.equipment);
            let (class, signals) = sites
                .entry(key.site)
                .or_default()
                .entry(key.area)
                .or_default()
                .entry(key.unit)
                .or_default()
                .entry(key.equipment)
                .or_default();
            if class.is_empty() {
                class.clone_from(&row.equipment_class);
            }
            signals.push(Signal::of(row));
        }
        let declined = stored.declined();
        let known: HashSet<(&str, &str)> = stored
            .rows
            .iter()
            .map(|r| (r.device.as_str(), r.address.as_str()))
            .collect();
        let not_in_mapping = configured
            .iter()
            .filter(|c| !known.contains(&(c.device.as_str(), c.address.as_str())))
            .count();
        Self {
            sites,
            declined,
            not_sure: stored.rows.len() - mapped - declined,
            not_in_mapping,
        }
    }

    fn unmapped(&self) -> usize {
        self.declined + self.not_sure + self.not_in_mapping
    }
}

/// Runs the command on the terminal.
pub fn run(config: &Path, args: &ModelShowArgs) -> anyhow::Result<()> {
    run_with(config, args, &mut std::io::stdout())
}

/// Runs the real model-show path with a caller-supplied output stream.
pub(crate) fn run_with(
    config: &Path,
    args: &ModelShowArgs,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    let channels = crate::workspace::load(config)?;
    let stored = crate::mapping_view::load(config)?;
    let configured = crate::mapping_import::configured_channels(&channels, false)?;
    let enterprise = channels.enterprise.as_ref().map_or("plant", |e| e.as_str());
    let ontology = crate::ontology::load_or_shipped(channels.ontology.as_deref());
    let classes: Option<HashSet<&str>> = match &args.class {
        Some(class) if !ontology.has_class(class) => {
            anyhow::bail!("\"{class}\" is not a machine type of the ontology (kyubi ontology show)")
        }
        Some(class) => Some(
            std::iter::once(class.as_str())
                .chain(ontology.descendants(class))
                .collect(),
        ),
        None => None,
    };
    render(
        &Model::build(&stored, &configured, classes.as_ref()),
        enterprise,
        args.json,
        out,
    )
}

fn render(model: &Model, enterprise: &str, json: bool, out: &mut dyn Write) -> anyhow::Result<()> {
    if json {
        return render_json(model, enterprise, out);
    }
    let bold = |text: String| style::paint(Stream::Out, Tone::Bold, text);
    let mut root = Tree::new(bold(enterprise.to_owned()));
    for (site, areas) in &model.sites {
        let mut site_tree = Tree::new(format!("site {}", bold(site.clone())));
        for (area, units) in areas {
            let mut area_tree = Tree::new(format!("area {}", bold(area.clone())));
            for (unit, equipment) in units {
                let mut unit_tree = Tree::new(format!("unit {}", bold(unit.clone())));
                for (name, (class, signals)) in equipment {
                    let class = if class.is_empty() {
                        style::paint(Stream::Out, Tone::Warn, "no machine type")
                    } else {
                        class.clone()
                    };
                    let mut equipment_tree = Tree::new(format!("{} ({class})", bold(name.clone())));
                    for s in signals {
                        let details = s.details();
                        equipment_tree.push(if details.is_empty() {
                            s.name.clone()
                        } else {
                            format!(
                                "{}  {}",
                                s.name,
                                style::paint(Stream::Out, Tone::Dim, format!("[{details}]"))
                            )
                        });
                    }
                    unit_tree.push(equipment_tree);
                }
                area_tree.push(unit_tree);
            }
            site_tree.push(area_tree);
        }
        root.push(site_tree);
    }
    if model.sites.is_empty() {
        writeln!(
            out,
            "{}",
            style::paint(
                Stream::Out,
                Tone::Warn,
                "Nothing is mapped yet: kyubi mapping import <file>"
            )
        )?;
    } else {
        write!(out, "{root}")?;
    }
    writeln!(
        out,
        "{}",
        style::paint(
            Stream::Out,
            Tone::Dim,
            format!(
                "Unmapped: {} tags ({} answered No, {} Not sure, {} not in the mapping file).",
                model.unmapped(),
                model.declined,
                model.not_sure,
                model.not_in_mapping
            )
        )
    )?;
    Ok(())
}

fn render_json(model: &Model, enterprise: &str, out: &mut dyn Write) -> anyhow::Result<()> {
    let sites: Vec<_> = model
        .sites
        .iter()
        .map(|(site, areas)| {
            let areas: Vec<_> = areas
                .iter()
                .map(|(area, units)| {
                    let units: Vec<_> = units
                        .iter()
                        .map(|(unit, equipment)| {
                            let equipment: Vec<_> = equipment
                                .iter()
                                .map(|(name, (class, signals))| {
                                    let signals: Vec<_> = signals
                                        .iter()
                                        .map(|s| {
                                            json!({
                                                "name": s.name,
                                                "measure": s.measure,
                                                "uom": s.uom,
                                                "min": s.min,
                                                "max": s.max,
                                            })
                                        })
                                        .collect();
                                    json!({"name": name, "machine_type": class, "signals": signals})
                                })
                                .collect();
                            json!({"name": unit, "equipment": equipment})
                        })
                        .collect();
                    json!({"name": area, "units": units})
                })
                .collect();
            json!({"name": site, "areas": areas})
        })
        .collect();
    let value = json!({
        "enterprise": enterprise,
        "sites": sites,
        "unmapped": {
            "total": model.unmapped(),
            "declined": model.declined,
            "not_sure": model.not_sure,
            "not_in_mapping": model.not_in_mapping,
        },
    });
    writeln!(out, "{}", serde_json::to_string_pretty(&value)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(unit: &str, equipment: &str, signal: &str, status: &str) -> RawMappingRow {
        RawMappingRow {
            device: "d".into(),
            address: format!("{equipment}.{signal}"),
            site: "pbg".into(),
            area: "salts".into(),
            unit: unit.into(),
            equipment: equipment.into(),
            equipment_class: "tank".into(),
            signal: signal.into(),
            signal_property: "level".into(),
            uom: "m".into(),
            min: "0".into(),
            max: "5".into(),
            status: status.into(),
            ..RawMappingRow::default()
        }
    }

    fn stored() -> Stored {
        Stored {
            rows: vec![
                row("u200", "tk-201", "level", "confirmed"),
                row("u200", "tk-202", "level", "confirmed"),
                row("u200", "tk-203", "level", "ignore"),
                row("u200", "tk-204", "level", "suggested"),
            ],
        }
    }

    #[test]
    fn the_tree_nests_site_area_unit_equipment_signal_and_summarises_the_rest() {
        let mut out = Vec::new();
        render(&Model::build(&stored(), &[], None), "gis", false, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        for line in [
            "site pbg",
            "area salts",
            "unit u200",
            "tk-201 (tank)",
            "level  [level, m, 0–5]",
            "Unmapped: 2 tags (1 answered No, 1 Not sure, 0 not in the mapping file).",
        ] {
            assert!(text.contains(line), "{line}: {text}");
        }
        assert!(
            !text.contains("tk-203"),
            "an unmapped tag is not in the tree: {text}"
        );
    }

    #[test]
    fn spellings_of_one_asset_are_one_node_with_one_machine_type() {
        let mut a = row("U200", "TK 201", "level", "confirmed");
        "Salts".clone_into(&mut a.area);
        let mut b = row("u200", "tk-201", "temp", "confirmed");
        "pump".clone_into(&mut b.equipment_class);
        let mut c = row("u200", "tk-201", "flow", "confirmed");
        "ber".clone_into(&mut c.site);
        let mut out = Vec::new();
        render(
            &Model::build(
                &Stored {
                    rows: vec![a, b, c],
                },
                &[],
                None,
            ),
            "gis",
            true,
            &mut out,
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&out).unwrap();
        let sites = value["sites"].as_array().unwrap();
        assert_eq!(sites.len(), 2, "{value}");
        let pbg = sites.iter().find(|s| s["name"] == "pbg").unwrap();
        let equipment = pbg["areas"][0]["units"][0]["equipment"].as_array().unwrap();
        assert_eq!(equipment.len(), 1, "{value}");
        assert_eq!(equipment[0]["name"], "tk-201");
        assert_eq!(equipment[0]["machine_type"], "tank");
        assert_eq!(equipment[0]["signals"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_class_filter_keeps_that_class_and_its_kinds() {
        let mut pump = row("u200", "p-101", "flow", "confirmed");
        "pump".clone_into(&mut pump.equipment_class);
        let mut reactor = row("u200", "r-301", "temp", "confirmed");
        "reactor".clone_into(&mut reactor.equipment_class);
        let stored = Stored {
            rows: vec![row("u200", "tk-201", "level", "confirmed"), pump, reactor],
        };
        let ontology = crate::ontology::shipped();
        let classes: HashSet<&str> = std::iter::once("vessel")
            .chain(ontology.descendants("vessel"))
            .collect();
        let mut out = Vec::new();
        render(
            &Model::build(&stored, &[], Some(&classes)),
            "gis",
            false,
            &mut out,
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("r-301 (reactor)"), "{text}");
        assert!(text.contains("tk-201 (tank)"), "{text}");
        assert!(!text.contains("p-101"), "{text}");
    }

    #[test]
    fn json_has_the_same_tree() {
        let mut out = Vec::new();
        render(&Model::build(&stored(), &[], None), "gis", true, &mut out).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&out).unwrap();
        let equipment = &value["sites"][0]["areas"][0]["units"][0]["equipment"];
        assert_eq!(equipment.as_array().unwrap().len(), 2);
        assert_eq!(equipment[0]["machine_type"], "tank");
        assert_eq!(equipment[0]["signals"][0]["max"], "5");
        assert_eq!(value["unmapped"]["total"], 2);
    }

    #[test]
    fn an_empty_mapping_says_so() {
        let mut out = Vec::new();
        render(
            &Model::build(&Stored { rows: Vec::new() }, &[], None),
            "gis",
            false,
            &mut out,
        )
        .unwrap();
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("Nothing is mapped yet")
        );
    }
}
