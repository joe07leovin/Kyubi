//! The fit check at Check and sign (docs/designs/output-mapping.md): for each output the draft
//! signs, does it take everything the model holds, lose parts (signed, the loss recorded in its
//! contract), or can't it take it (refused)? On a good sign each output's contract is kept where
//! its host reads it, so every later batch is checked against the target.
use super::Ports;
use kyubi_engine_api as api;
use kyubi_output_mapping::{Central, Contract, Fit, Target, fit};
use std::collections::BTreeSet;

/// One output's fit and the contract it would be signed with.
pub(crate) struct OutputFit {
    /// The output (connection) name.
    pub output: String,
    /// What the check found.
    pub fit: Fit,
    /// The contract to keep; none for an output whose card says nothing about what it carries.
    pub contract: Option<Contract>,
}

impl OutputFit {
    /// The plain line for the sign record and the screen.
    pub(crate) fn line(&self) -> String {
        match &self.fit {
            Fit::TakesEverything { .. } => format!("{}: takes everything", self.output),
            Fit::Loses(parts) => format!(
                "{}: loses {}",
                self.output,
                parts.iter().cloned().collect::<Vec<_>>().join(", ")
            ),
            Fit::CantTake(why) => format!("{}: can't take it: {why}", self.output),
            Fit::Unknown => format!(
                "{}: its card says nothing about what it carries",
                self.output
            ),
        }
    }
}

/// The central groups a draft's model holds: a site with sources holds its tree, readings and
/// current values; a chosen schema adds kinds and the has-part tree.
pub(crate) fn held(draft: &api::SetupDraft) -> BTreeSet<String> {
    let mut held = BTreeSet::new();
    if !draft.sources.is_empty() {
        held.extend(["tree", "reading", "current"].map(String::from));
    }
    if draft.schema.is_some() {
        held.extend(["kind", "has_part"].map(String::from));
    }
    held
}

impl Ports {
    /// The fit of every output the draft signs, with the contract each would carry: the one
    /// signed before when it still maps the same edge schema, else Kyubi's proposal.
    pub(crate) fn output_fits(&self, draft: &api::SetupDraft) -> Result<Vec<OutputFit>, String> {
        if draft.outputs.is_empty() {
            return Ok(Vec::new());
        }
        let central = Central::shipped().map_err(|e| e.to_string())?;
        let (library, settings) =
            kyubi_collector::output_contracts::library().map_err(|e| format!("{e:#}"))?;
        let policy =
            kyubi_collector::settings::effective(&self.config).map_err(|e| format!("{e:#}"))?;
        let artifacts = kyubi_config::packages::DirectoryPackages::in_state(
            &kyubi_collector::state::dir(&self.config),
            policy.packages,
        )
        .and_then(|repository| repository.artifacts())
        .map_err(|e| format!("the installed packages cannot be read: {e}"))?;
        let folder = kyubi_collector::output_contracts::folder(&self.config);
        let held = held(draft);
        let mut out = Vec::new();
        for output in &draft.outputs {
            let card = artifacts
                .iter()
                .find(|(p, _)| p.manifest.id == output.adapter)
                .and_then(|(p, artifact)| {
                    crate::presentation::card_text(p, artifact, settings.max_bytes)
                });
            let target = card
                .as_deref()
                .map(|text| Target::of_card(text, &central, &library))
                .transpose()
                .map_err(|e| format!("{}: {e}", output.id))?
                .flatten();
            let Some(target) = target else {
                out.push(OutputFit {
                    output: output.id.clone(),
                    fit: Fit::Unknown,
                    contract: None,
                });
                continue;
            };
            let schema = library
                .get(&target.edge_schema)
                .ok_or_else(|| format!("{}: no edge schema {}", output.id, target.edge_schema))?;
            let before = kyubi_collector::output_contracts::signed(
                folder.parent().unwrap_or(&folder),
                &output.id,
                &settings,
            )
            .map_err(|e| format!("{e:#}"))?;
            let contract = match before {
                Some(c) if c.base == schema.cite() => c,
                previous => {
                    let mut c = Contract::propose(&output.id, schema, &central, None);
                    c.version = previous.map_or(1, |p| p.version.saturating_add(1));
                    c
                }
            };
            let found = fit(&held, Some(&target), schema, &contract, &central);
            out.push(OutputFit {
                output: output.id.clone(),
                fit: found,
                contract: Some(contract),
            });
        }
        Ok(out)
    }

    /// Keep each output's contract where its host reads it (see [`keep`]).
    pub(crate) fn keep_contracts(&self, fits: &[OutputFit], by: &str) -> Result<(), String> {
        let settings = kyubi_output_mapping::Settings::shipped().map_err(|e| e.to_string())?;
        keep(
            &kyubi_collector::output_contracts::folder(&self.config),
            &settings,
            fits,
            by,
        )
    }
}

/// Keep each output's contract in `folder`, with the loss the signer accepted recorded in it.
/// An unchanged contract is not written again.
pub(crate) fn keep(
    folder: &std::path::Path,
    settings: &kyubi_output_mapping::Settings,
    fits: &[OutputFit],
    by: &str,
) -> Result<(), String> {
    for f in fits {
        let Some(contract) = &f.contract else {
            continue;
        };
        let mut contract = contract.clone();
        if let Fit::Loses(parts) = &f.fit {
            contract.losses = parts.clone();
        }
        let before = kyubi_collector::output_contracts::signed(
            folder.parent().unwrap_or(folder),
            &f.output,
            settings,
        )
        .map_err(|e| format!("{e:#}"))?;
        if before
            .as_ref()
            .is_some_and(|b| b.digest() == contract.digest())
        {
            continue;
        }
        let bytes = serde_json::to_vec_pretty(&contract).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(folder)
            .and_then(|()| kyubi_fs::save(&folder.join(format!("{}.json", f.output)), &bytes))
            .map_err(|e| format!("the contract of {} was not kept: {e}", f.output))?;
        tracing::info!(
            "contract {} signed by {by}: {} ({})",
            contract.cite(),
            contract.digest(),
            f.line()
        );
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn draft() -> api::SetupDraft {
        serde_json::from_value(serde_json::json!({ "sources": [], "outputs": [] })).unwrap()
    }

    #[test]
    fn a_site_holds_its_tree_and_readings_once_it_has_a_source_and_kinds_once_it_has_a_schema() {
        let mut d = draft();
        assert!(held(&d).is_empty());
        d.schema = Some("isa95".into());
        assert_eq!(held(&d), ["has_part", "kind"].map(String::from).into());
    }

    #[test]
    fn a_loss_is_recorded_in_the_kept_contract_and_an_unchanged_one_is_not_written_again() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(kyubi_collector::output_contracts::FOLDER);
        let settings = kyubi_output_mapping::Settings::shipped().unwrap();
        let contract = Contract {
            output: "test-db".into(),
            version: 1,
            base: "postgres-context@1".into(),
            losses: BTreeSet::new(),
            line: vec![],
        };
        let loses = OutputFit {
            output: "test-db".into(),
            fit: Fit::Loses(["relationship".to_owned()].into()),
            contract: Some(contract),
        };
        assert_eq!(loses.line(), "test-db: loses relationship");
        keep(&folder, &settings, std::slice::from_ref(&loses), "alice").unwrap();
        let kept = kyubi_collector::output_contracts::signed(dir.path(), "test-db", &settings)
            .unwrap()
            .unwrap();
        assert_eq!(kept.losses, ["relationship".to_owned()].into());
        // Kept again unchanged: the file is not rewritten.
        let path = folder.join("test-db.json");
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        keep(&folder, &settings, std::slice::from_ref(&loses), "alice").unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            before
        );
        // An output whose card says nothing is kept with no contract: it runs as before.
        let unknown = OutputFit {
            output: "other".into(),
            fit: Fit::Unknown,
            contract: None,
        };
        keep(&folder, &settings, &[unknown], "alice").unwrap();
        assert!(!folder.join("other.json").exists());
    }

    #[test]
    fn an_output_that_cannot_take_the_model_says_why_in_one_line() {
        let f = OutputFit {
            output: "test-db".into(),
            fit: Fit::CantTake("needs reading.value; none mapped".into()),
            contract: None,
        };
        assert_eq!(
            f.line(),
            "test-db: can't take it: needs reading.value; none mapped"
        );
    }
}
