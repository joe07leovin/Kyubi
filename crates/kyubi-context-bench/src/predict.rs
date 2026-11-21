use crate::{Coverage, Field, Predictions, Result, Set, read};
use kyubi_adapter_contract::discovery::{BrowseVariable, EngineeringProperties};
use kyubi_context::{
    mapping_export::{Suggest, merge},
    mapping_ontology::Ontology,
    mapping_prefill::Known,
    naming_pack::Naming,
    schema_pack::{Catalog, Engine, Selection},
};
use kyubi_core::{PayloadEncoding, UnitOfMeasure};
use serde::Deserialize;
use std::{
    collections::HashMap,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    schema_directory: PathBuf,
    schema: Vec<String>,
    naming_directory: PathBuf,
    naming: Vec<String>,
    dictionary: PathBuf,
    dictionary_packs: Vec<String>,
    coverage: PathBuf,
}

pub(crate) fn load(
    dir: &Path,
    empty: bool,
    budget: NonZeroUsize,
) -> Result<(Engine, Ontology, Coverage)> {
    if empty {
        return Ok((
            Engine::empty(budget),
            Ontology::new(vec![], vec![], vec![]),
            Coverage::new(),
        ));
    }
    let profile: Profile = read(&dir.join("profile.toml"))?;
    let engine = Catalog::load(&dir.join(profile.schema_directory), budget)?
        .select(&Selection {
            packs: profile.schema,
            ..Default::default()
        })?
        .with_naming(
            Naming::load(&dir.join(profile.naming_directory), &profile.naming, budget)
                .map_err(anyhow::Error::msg)?,
        );
    let dictionary = kyubi_context::dictionary_pack::Dictionary::load(
        &dir.join(profile.dictionary),
        &profile.dictionary_packs,
        budget,
    )
    .map_err(anyhow::Error::msg)?;
    let ontology = dictionary.ontology;
    let path = dir.join(profile.coverage);
    let coverage: Coverage = if path.try_exists()? {
        read(&path)?
    } else {
        Coverage::new()
    };
    anyhow::ensure!(
        coverage
            .iter()
            .all(|(id, term)| !id.is_empty() && !term.is_empty()),
        "coverage entries require a concept and a term; omit uncovered concepts"
    );
    Ok((engine, ontology, coverage))
}

pub(crate) fn run(
    set: &Set,
    fields: &[Field],
    engine: &Engine,
    ontology: &Ontology,
) -> Result<Predictions> {
    let variables = set
        .tags
        .iter()
        .map(|tag| {
            Ok(BrowseVariable {
                names: None,
                node: tag.id.clone(),
                name: tag.name.clone(),
                display_name: tag.name.clone(),
                path: serde_json::from_str(&tag.path)?,
                parent_type: (!tag.parent_type.is_empty()).then(|| tag.parent_type.clone()),
                suggested: PayloadEncoding::Json,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut properties = HashMap::new();
    for tag in &set.tags {
        if !tag.unit.is_empty() {
            properties.insert(
                tag.id.clone(),
                EngineeringProperties {
                    unit: Some(UnitOfMeasure::new(&tag.unit)?),
                    range: None,
                },
            );
        }
    }
    let schema = engine.mapping_schema()?;
    let known = Known::default();
    let suggest = Suggest {
        schema: &schema,
        rules: &[],
        known: &known,
        complete: true,
        ontology,
    };
    let rows = merge(vec![], &set.id, &variables, &[], &properties, &suggest).rows;
    Ok(rows
        .into_iter()
        .flat_map(|row| {
            fields.iter().map(move |f| {
                (
                    (row.address.clone(), f.id.clone()),
                    row.cell(&f.column).to_owned(),
                )
            })
        })
        .collect())
}
