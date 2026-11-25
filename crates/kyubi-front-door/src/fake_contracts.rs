//! The simulated outputs' mapping contracts, made by the real library from the shipped edge
//! schemas (EXAMPLE outputs): one signed and losing relationships, one paused because its target
//! dropped a mapped column, and an archive in the same database as the first, whose table names
//! carry a suffix with the reason (the first holds the plain names).
use kyubi_engine_api::{Error, OutputContractsView};
use kyubi_output_mapping::{Central, Contract, Fit, Library, Settings, output_view};
use std::collections::BTreeSet;

/// Contract changes applied in the simulator: per output, its versions since the shipped one
/// and the lines a person changed (field to central part, or unmapped).
#[derive(Debug, Default, Clone)]
pub(crate) struct Edits {
    versions: std::collections::BTreeMap<String, u32>,
    lines: std::collections::BTreeMap<(String, String), Option<String>>,
    tables: std::collections::BTreeMap<(String, String), String>,
}

impl Edits {
    /// A line changed by `by`: applied as the contract's next version.
    pub(crate) fn line(&mut self, output: &str, field: &str, part: Option<&str>) {
        self.lines.insert(
            (output.to_owned(), field.to_owned()),
            part.map(str::to_owned),
        );
        *self.versions.entry(output.to_owned()).or_default() += 1;
    }
    /// A table renamed: applied as the contract's next version, refused (nothing changed) when
    /// the name is not one a table may have or another output in its database holds it.
    pub(crate) fn table(&mut self, output: &str, role: &str, name: &str) -> Result<(), Error> {
        let mut next = self.clone();
        next.tables
            .insert((output.to_owned(), role.to_owned()), name.to_owned());
        *next.versions.entry(output.to_owned()).or_default() += 1;
        let view = edited(&next)?;
        let shown = view
            .outputs
            .iter()
            .find(|o| o.output == output)
            .and_then(|o| o.contract.as_ref())
            .ok_or(Error::NotFound)?;
        if !shown
            .tables
            .iter()
            .any(|t| t.role == role && t.name == name)
        {
            return Err(Error::InvalidRequest);
        }
        *self = next;
        Ok(())
    }
    /// The proposed change signed: the next version.
    pub(crate) fn proposal(&mut self, output: &str) {
        *self.versions.entry(output.to_owned()).or_default() += 1;
    }
}

pub(crate) fn edited(edits: &Edits) -> Result<OutputContractsView, Error> {
    let central = Central::shipped().map_err(|_| Error::Unavailable)?;
    let settings = Settings::shipped().map_err(|_| Error::Unavailable)?;
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/edge");
    let library = Library::load(&folder, &central, &settings).map_err(|_| Error::Unavailable)?;
    let held: BTreeSet<String> = central.groups().iter().map(|g| g.name.clone()).collect();
    let mut outputs = Vec::new();
    // Contracts already made for the outputs in the simulated plant database.
    let mut database: Vec<Contract> = Vec::new();
    for (name, schema, paused, shared) in [
        ("simulated-output", "postgres-context", None, true),
        (
            "example-uns",
            "uns-isa95",
            Some("contract broken: `payload.value` is gone".to_owned()),
            false,
        ),
        ("simulated-archive", "postgres-context", None, true),
    ] {
        let Some(schema) = library.get(schema) else {
            continue;
        };
        let taken = kyubi_output_mapping::taken(&database);
        let mut contract =
            Contract::propose(name, schema, &central, None).clear_of(&taken, &settings);
        contract.version = 1 + edits.versions.get(name).copied().unwrap_or(0);
        for ((output, role), table) in &edits.tables {
            if output == name {
                contract =
                    kyubi_output_mapping::with_table(&contract, role, table, "simulated person");
            }
        }
        if contract.check(schema, &central, &settings).is_err() || contract.clash(&taken).is_err() {
            return Err(Error::InvalidRequest);
        }
        if shared {
            database.push(contract.clone());
        }
        for ((output, field), part) in &edits.lines {
            if output != name {
                continue;
            }
            contract.line.retain(|l| &l.field != field);
            if let Some(part) = part {
                contract.line.push(kyubi_output_mapping::Line {
                    part: part.clone(),
                    field: field.clone(),
                    by: "simulated person".into(),
                });
            }
        }
        let target = kyubi_output_mapping::Target {
            accepts: held.clone(),
            style: schema.style.clone(),
            edge_schema: schema.id.clone(),
        };
        let fit: Fit = kyubi_output_mapping::fit(&held, Some(&target), schema, &contract, &central);
        if let Fit::Loses(parts) = &fit {
            contract.losses = parts.clone();
        }
        outputs.push(output_view(
            name,
            Some(&contract),
            &fit,
            None,
            paused,
            Some(schema),
            &central,
        ));
    }
    Ok(OutputContractsView { outputs })
}

/// The simulated "What arrived": EXAMPLE rows for a SQL output, a plain refusal for one that
/// cannot read back (as the real packages answer), paged by the shipped settings.
pub(crate) fn arrived(
    output: &str,
    after: Option<&str>,
) -> Result<kyubi_engine_api::OutputArrivedView, Error> {
    let settings = Settings::shipped().map_err(|_| Error::Unavailable)?;
    let limit = settings.arrived.default.min(settings.arrived.max);
    if output.contains("mqtt") {
        return Ok(kyubi_engine_api::OutputArrivedView {
            output: output.to_owned(),
            items: vec![],
            next: None,
            unavailable: Some(
                "an MQTT broker keeps no history to read back; subscribe to the output's topics to see what arrives".into(),
            ),
        });
    }
    let total = 120usize;
    let skip: usize = after
        .map_or(Ok(0), str::parse)
        .map_err(|_| Error::InvalidRequest)?;
    let items = (skip..total.min(skip + limit))
        .map(|i| kyubi_engine_api::ArrivedRow {
            place: "example_readings".into(),
            text: format!(
                r#"{{"log_id":"EXAMPLE","position":{},"point":"EXAMPLE-P-101/speed","value_f64":{}}}"#,
                total - i,
                1480 + (i % 7)
            ),
        })
        .collect::<Vec<_>>();
    let next = (skip + items.len() < total).then(|| (skip + items.len()).to_string());
    Ok(kyubi_engine_api::OutputArrivedView {
        output: output.to_owned(),
        items,
        next,
        unavailable: None,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::Edits;

    #[test]
    fn the_archive_in_the_same_database_gets_suffixed_names_with_the_reason_and_a_rename_applies() {
        let mut edits = Edits::default();
        let v = super::edited(&edits).unwrap();
        let tables = |v: &kyubi_engine_api::OutputContractsView, o: &str| {
            v.outputs
                .iter()
                .find(|x| x.output == o)
                .unwrap()
                .contract
                .clone()
                .unwrap()
                .tables
        };
        let plain = tables(&v, "simulated-output");
        assert!(
            plain
                .iter()
                .any(|t| t.name == "assets_current" && t.why.is_none())
        );
        let archive = tables(&v, "simulated-archive");
        let assets = archive.iter().find(|t| t.role == "asset.current").unwrap();
        assert!(
            assets.name.starts_with("assets_current_"),
            "{}",
            assets.name
        );
        assert_eq!(
            assets.why.as_deref(),
            Some("assets_current is already used by simulated-output in the same database")
        );
        edits
            .table("simulated-output", "asset.current", "plant_assets")
            .unwrap();
        let v = super::edited(&edits).unwrap();
        let one = v.outputs[0].contract.as_ref().unwrap();
        assert_eq!(one.cite, "simulated-output@2");
        assert!(
            one.tables
                .iter()
                .any(|t| t.name == "plant_assets" && t.by == "simulated person")
        );
        // Hostile, or held by the other output in the database: refused, nothing changed.
        for bad in ["x; drop table y", "select", "parts_current"] {
            assert!(
                edits
                    .table("simulated-output", "asset.current", bad)
                    .is_err()
            );
        }
        let held = archive
            .iter()
            .find(|t| t.role == "part.current")
            .unwrap()
            .name
            .clone();
        assert!(
            edits
                .table("simulated-output", "point.current", &held)
                .is_err()
        );
        assert_eq!(
            super::edited(&edits).unwrap().outputs[0]
                .contract
                .as_ref()
                .unwrap()
                .cite,
            "simulated-output@2"
        );
    }

    #[test]
    fn a_changed_line_and_a_signed_proposal_become_the_next_versions() {
        let mut edits = Edits::default();
        edits.line("simulated-output", "site.name", Some("area"));
        let v = super::edited(&edits).unwrap();
        let one = &v.outputs[0].contract.as_ref().unwrap();
        assert_eq!(one.cite, "simulated-output@2");
        assert!(
            one.lines
                .iter()
                .any(|l| l.field == "site.name" && l.part == "area")
        );
        edits.line("simulated-output", "site.name", None);
        edits.proposal("simulated-output");
        let v = super::edited(&edits).unwrap();
        let one = &v.outputs[0].contract.as_ref().unwrap();
        assert_eq!(one.cite, "simulated-output@4");
        assert!(!one.lines.iter().any(|l| l.field == "site.name"));
    }

    #[test]
    fn the_simulated_outputs_show_a_signed_contract_and_one_paused_by_a_broken_contract() {
        let v = super::edited(&Edits::default()).unwrap();
        assert_eq!(v.outputs.len(), 3);
        assert!(
            v.outputs
                .iter()
                .all(|o| o.contract.is_some() && !o.fields.is_empty())
        );
        assert!(v.outputs.iter().any(|o| {
            o.paused
                .as_deref()
                .is_some_and(|p| p.starts_with("contract broken:"))
        }));
    }
}
