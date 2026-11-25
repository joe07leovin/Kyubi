//! The simulated outputs' mapping contracts, made by the real library from the shipped edge
//! schemas (EXAMPLE outputs): one signed and losing relationships, one paused because its target
//! dropped a mapped column.
use kyubi_engine_api::{Error, OutputContractsView};
use kyubi_output_mapping::{Central, Contract, Fit, Library, Settings, output_view};
use std::collections::BTreeSet;

pub(crate) fn view() -> Result<OutputContractsView, Error> {
    let central = Central::shipped().map_err(|_| Error::Unavailable)?;
    let settings = Settings::shipped().map_err(|_| Error::Unavailable)?;
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/edge");
    let library = Library::load(&folder, &central, &settings).map_err(|_| Error::Unavailable)?;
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
        contract.version = 1;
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn the_simulated_outputs_show_a_signed_contract_and_one_paused_by_a_broken_contract() {
        let v = super::view().unwrap();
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
