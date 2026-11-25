//! The simulated outputs' mapping contracts, made by the real library from the shipped edge
//! schemas (EXAMPLE outputs): one signed and losing relationships, one paused because its target
//! dropped a mapped column.
use kyubi_engine_api::{Error, OutputContractsView};
use kyubi_output_mapping::{Central, Contract, Fit, Library, Settings, output_view};
use std::collections::BTreeSet;

/// Contract changes applied in the simulator: per output, its versions since the shipped one
/// and the lines a person changed (field to central part, or unmapped).
#[derive(Debug, Default, Clone)]
pub(crate) struct Edits {
    versions: std::collections::BTreeMap<String, u32>,
    lines: std::collections::BTreeMap<(String, String), Option<String>>,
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
    /// The proposed change signed: the next version.
    pub(crate) fn proposal(&mut self, output: &str) {
        *self.versions.entry(output.to_owned()).or_default() += 1;
    }
}

/// The central schema, the shipped limits and the edge-schema library beside the repository,
/// as the simulator reads them for outputs and sources alike.
pub(crate) fn library() -> Result<(Central, Settings, Library), Error> {
    let central = Central::shipped().map_err(|_| Error::Unavailable)?;
    let settings = Settings::shipped().map_err(|_| Error::Unavailable)?;
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/edge");
    let library = Library::load(&folder, &central, &settings).map_err(|_| Error::Unavailable)?;
    Ok((central, settings, library))
}

pub(crate) fn edited(edits: &Edits) -> Result<OutputContractsView, Error> {
    let (central, _, library) = library()?;
    let held: BTreeSet<String> = central.groups().iter().map(|g| g.name.clone()).collect();
    let mut outputs = Vec::new();
    for (name, schema, paused) in [
        ("simulated-output", "postgres-context", None),
        (
            "example-uns",
            "uns-isa95",
            Some("contract broken: `payload.value` is gone".to_owned()),
        ),
    ] {
        let Some(schema) = library.get(schema) else {
            continue;
        };
        let mut contract = Contract::propose(name, schema, &central, None);
        contract.version = 1 + edits.versions.get(name).copied().unwrap_or(0);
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
        assert_eq!(v.outputs.len(), 2);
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
