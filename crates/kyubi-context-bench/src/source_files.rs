//! Addresses-only observations and independently generated source files. The
//! predictor receives extracted metadata, never the separate answer cells.
use crate::*;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    limits: kyubi_names::Limits,
    columns: kyubi_names::Columns,
}
/// Compare bare addresses with the literal names recovered from generated files.
/// Only per-role counts leave this function, including for held-out input roles.
pub fn files_baseline(
    root: &Path,
    generated: &Path,
) -> Result<BTreeMap<String, BTreeMap<String, Counts>>> {
    let config = Config::load(root)?;
    let policy: Policy = read(&root.join("source-files.toml"))?;
    let (engine, ontology, coverage) =
        predict::load(&root.join(&config.shipped), false, config.pack_budget)?;
    let mut result = BTreeMap::new();
    for (role, input) in &config.roles {
        let dirs = generate_role(root, role, input.seed, &generated.join(role), None)?;
        let mut raw = Vec::new();
        let mut named = Vec::new();
        let mut assignments = Vec::new();
        for dir in dirs {
            let mut set = Set::load(&dir, &config.fields)?;
            // The file holds observations, not truth or vocabulary concepts.
            let mut text = String::new();
            for tag in &set.tags {
                for value in [&tag.id, &tag.name, &tag.parent_type, &tag.unit] {
                    ensure!(
                        !value.contains(['\t', '\r', '\n']),
                        "unrepresentable source field"
                    );
                }
                text.push_str(&format!(
                    "{}\t{}\t{}\t{}\n",
                    tag.id, tag.name, tag.parent_type, tag.unit
                ));
            }
            fs::write(dir.join("names.tsv"), &text)?;
            let columns = policy.columns.clone();
            let extracted = kyubi_names::tabbed(&text, columns, policy.limits)
                .map_err(|e| anyhow::anyhow!("source file refused: {e:?}"))?;
            for tag in &mut set.tags {
                tag.name = tag.id.clone();
                tag.path = "[]".into();
                tag.unit.clear();
                tag.parent_type.clear();
            }
            csv_write(&dir.join("tags.csv"), &set.tags)?;
            let mut supplied = Set {
                id: set.id.clone(),
                tags: set.tags.clone(),
                answers: set.answers.clone(),
            };
            for tag in &mut supplied.tags {
                let point = extracted
                    .points
                    .iter()
                    .find(|p| p.channel.address == tag.id)
                    .context("missing generated address")?;
                tag.name = point.name.clone();
                tag.path = serde_json::to_string(&point.path)?;
                let names = point
                    .hints
                    .names
                    .as_ref()
                    .context("missing literal metadata")?;
                tag.unit = names.unit.clone().unwrap_or_default();
                tag.parent_type = names.data_type.clone().unwrap_or_default();
            }
            raw.push(set);
            named.push(supplied);
            assignments.push(Assignment {
                role: role.clone(),
                gaps: false,
            });
        }
        let mut modes = BTreeMap::new();
        for (mode, sets) in [("addresses", raw), ("files", named)] {
            let predictions = sets
                .iter()
                .map(|s| predict::run(s, &config.fields, &engine, &ontology))
                .collect::<Result<Vec<_>>>()?;
            let report = score_predictions(
                &sets,
                &config.fields,
                &predictions,
                &coverage,
                &engine.mapping_schema()?,
                &assignments,
            )?;
            modes.insert(mode.into(), report.total);
        }
        result.insert(role.clone(), modes);
    }
    Ok(result)
}
