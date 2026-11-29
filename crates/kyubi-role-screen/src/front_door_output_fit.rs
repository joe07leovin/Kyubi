//! The fit check at Check and sign (docs/designs/output-mapping.md): for each output the draft
//! signs, does it take everything the model holds, lose parts (signed, the loss recorded in its
//! contract), or can't it take it (refused)? On a good sign each output's contract is kept where
//! its host reads it, so every later batch is checked against the target.
use super::Ports;
use kyubi_adapter_contract::operations::StatusRead as _;
use kyubi_engine_api as api;
use kyubi_output_mapping::{Central, Contract, Fit, Target, fit};
use std::collections::BTreeSet;

/// One output's fit and the contract it would be signed with.
pub(crate) struct OutputFit {
    /// The output (connection) name.
    pub output: String,
    /// What the check found.
    pub fit: Fit,
    /// Capabilities read from this output's installed card.
    target: Option<Target>,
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
        // The outputs running now: one the person neither added nor opened in this draft is
        // untouched, and a sign never gives it a first map (docs/designs/output-map-gate.md).
        let running: BTreeSet<String> = kyubi_base::connections::exported(&self.config)
            .map(|active| active.connections.into_iter().map(|c| c.id).collect())
            .unwrap_or_default();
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
                    target: None,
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
            if before.is_none() && untouched(output, &running) {
                // It keeps delivering as it did; its first map is signed on its own page.
                out.push(OutputFit {
                    output: output.id.clone(),
                    target: Some(target),
                    fit: Fit::Unknown,
                    contract: None,
                });
                continue;
            }
            let contract = match before {
                Some(c) if c.base == schema.cite() => c,
                previous => {
                    // Readable table names; a suffix only where another output in the same
                    // database already holds the name (earlier in this draft, or signed).
                    let taken = shared_names(draft, &output.id, &out, &folder, &settings)?;
                    let mut c = Contract::propose(&output.id, schema, &central, None)
                        .clear_of(&taken, &settings);
                    c.version = previous.map_or(1, |p| p.version.saturating_add(1));
                    c
                }
            };
            let found = match contract.check(schema, &central, &settings) {
                Ok(()) => fit(&held, Some(&target), schema, &contract, &central),
                Err(error) => Fit::CantTake(error.to_string()),
            };
            out.push(OutputFit {
                output: output.id.clone(),
                target: Some(target),
                fit: found,
                contract: Some(contract),
            });
        }
        Ok(out)
    }

    /// What actually landed at `output`'s target, newest first: its package reads it back
    /// (bounded by the output-mapping settings: 50 by default, a hard upper bound, paged).
    /// A package that cannot read back says why, in plain words; nothing is changed.
    pub(crate) fn arrived_view(
        &self,
        output: &str,
        after: Option<String>,
    ) -> Result<api::OutputArrivedView, api::Error> {
        let (_, settings) =
            kyubi_collector::output_contracts::library().map_err(|_| api::Error::Unavailable)?;
        let limit = std::num::NonZeroUsize::new(settings.arrived.default.min(settings.arrived.max))
            .ok_or(api::Error::Unavailable)?;
        let credentials = kyubi_base::secrets::resolver(&self.config);
        let read = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| api::Error::Unavailable)
            .map(|runtime| {
                runtime.block_on(async {
                    let launch = self.output_launch(output, credentials.as_ref()).await?;
                    kyubi_collector::run_kokonoe::arrived(
                        &self.config,
                        launch,
                        credentials.as_ref(),
                        &self.owners,
                        limit,
                        after,
                    )
                    .await
                })
            })?;
        Ok(match read {
            Ok((items, next)) => api::OutputArrivedView {
                output: output.to_owned(),
                items: items
                    .into_iter()
                    .map(|i| api::ArrivedRow {
                        place: i.place,
                        text: i.text,
                    })
                    .collect(),
                next,
                unavailable: None,
            },
            Err(error) => {
                let why = format!("{error:#}").replace(['\r', '\n'], " ");
                tracing::info!("What arrived at {output}: {why}");
                api::OutputArrivedView {
                    output: output.to_owned(),
                    items: Vec::new(),
                    next: None,
                    unavailable: Some(why),
                }
            }
        })
    }

    /// "Will send" for `output` under `lines` (the map as shown, signed or not): their fit, and
    /// what the output's own package renders for the newest readings, nothing sent (bounded
    /// by the output-mapping settings, secrets masked). A package that cannot render without
    /// sending, or no reading yet, is said in plain words; lines that make no contract this
    /// output takes are refused.
    pub(crate) fn preview_view(
        &self,
        output: &str,
        lines: &[api::PreviewLine],
    ) -> Result<api::OutputPreviewView, api::Error> {
        let (_, draft) = self.setup_draft()?;
        let fits = self.output_fits(&draft).map_err(|e| {
            tracing::warn!("Will send at {output}: {e}");
            api::Error::Unavailable
        })?;
        let shown = fits
            .iter()
            .find(|f| f.output == output)
            .ok_or(api::Error::NotFound)?;
        let central = Central::shipped().map_err(|_| api::Error::Unavailable)?;
        let (library, settings) =
            kyubi_collector::output_contracts::library().map_err(|_| api::Error::Unavailable)?;
        let folder = kyubi_collector::output_contracts::folder(&self.config);
        let base = kyubi_collector::output_contracts::signed(
            folder.parent().unwrap_or(&folder),
            output,
            &settings,
        )
        .map_err(|_| api::Error::Unavailable)?
        .or_else(|| shown.contract.clone())
        .ok_or(api::Error::NotFound)?;
        let schema = library
            .get(base.base.split('@').next().unwrap_or_default())
            .ok_or(api::Error::Unavailable)?;
        let contract = kyubi_output_mapping::unsigned(&base, lines, schema, &central, &settings)
            .map_err(|e| {
                tracing::info!("Will send at {output} refused: {e}");
                api::Error::InvalidRequest
            })?;
        let target = shown.target.as_ref().ok_or(api::Error::Unavailable)?;
        if target.edge_schema != schema.id {
            return Err(api::Error::Conflict);
        }
        let fit = kyubi_output_mapping::fit_view(&kyubi_output_mapping::fit(
            &held(&draft),
            Some(target),
            schema,
            &contract,
            &central,
        ));
        let (records, items) = (
            std::num::NonZeroUsize::new(settings.preview.records).ok_or(api::Error::Unavailable)?,
            std::num::NonZeroUsize::new(settings.preview.items).ok_or(api::Error::Unavailable)?,
        );
        let mapped = kyubi_collector::output_contracts::mapped_lines(&contract, schema);
        let credentials = kyubi_base::secrets::resolver(&self.config);
        let rendered = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| api::Error::Unavailable)
            .map(|runtime| {
                runtime.block_on(async {
                    let launch = self.output_launch(output, credentials.as_ref()).await?;
                    kyubi_collector::run_kokonoe::preview(
                        &self.config,
                        launch,
                        credentials.as_ref(),
                        &self.owners,
                        mapped,
                        records,
                        items,
                    )
                    .await
                })
            })?;
        Ok(match rendered {
            Ok((items, more, at)) => api::OutputPreviewView {
                output: output.to_owned(),
                fit,
                items: items
                    .into_iter()
                    .map(|i| api::PreviewItemView {
                        place: i.place,
                        pieces: i
                            .pieces
                            .into_iter()
                            .map(|p| api::PreviewPieceView {
                                text: p.text,
                                field: p.field,
                                value: p.value,
                            })
                            .collect(),
                    })
                    .collect(),
                more,
                at_ms: at.map(|t| u64::try_from(t.get()).unwrap_or_default()),
                unavailable: None,
            },
            Err(error) => {
                let why = format!("{error:#}").replace(['\r', '\n'], " ");
                tracing::info!("Will send at {output}: {why}");
                api::OutputPreviewView {
                    output: output.to_owned(),
                    fit,
                    items: Vec::new(),
                    more: 0,
                    at_ms: None,
                    unavailable: Some(why),
                }
            }
        })
    }

    /// The running launch of one configured output, as its host would start it.
    async fn output_launch(
        &self,
        output: &str,
        credentials: &dyn kyubi_credentials::CredentialProvider,
    ) -> anyhow::Result<kyubi_config::installed_sources::Launch> {
        let candidate = kyubi_base::connections::exported(&self.config)?;
        let text = toml::to_string_pretty(&candidate)?;
        let (_, launches, _) =
            kyubi_base::connections::review_candidate(&self.config, candidate, text, credentials)?;
        launches
            .into_iter()
            .find(|l| {
                l.connection.id == output
                    && l.connection.resource == kyubi_adapter_contract::adapter::ResourceKind::Sink
            })
            .ok_or_else(|| anyhow::anyhow!("no output named {output} is configured here"))
    }

    /// Every output's contract as the screens show it: its map, its lines, the fit now, the
    /// change Kyubi proposes when the model grew (never applied by itself), and why its host
    /// holds deliveries when the contract broke.
    pub(crate) fn contracts_view(&self) -> Result<api::OutputContractsView, api::Error> {
        let (_, draft) = self.setup_draft()?;
        let fits = self.output_fits(&draft).map_err(|e| {
            tracing::warn!("the outputs' contracts cannot be shown: {e}");
            api::Error::Unavailable
        })?;
        let central = Central::shipped().map_err(|_| api::Error::Unavailable)?;
        let (library, settings) =
            kyubi_collector::output_contracts::library().map_err(|_| api::Error::Unavailable)?;
        let folder = kyubi_collector::output_contracts::folder(&self.config);
        let policy = kyubi_collector::settings::effective(&self.config)
            .map_err(|_| api::Error::Unavailable)?;
        let snapshot = kyubi_collector::operations::Backend {
            state: kyubi_collector::state::dir(&self.config),
            max_bytes: policy.runtime.operations_max_bytes.get(),
        }
        .snapshot()
        .ok();
        let mut outputs = Vec::new();
        for f in &fits {
            let signed = kyubi_collector::output_contracts::signed(
                folder.parent().unwrap_or(&folder),
                &f.output,
                &settings,
            )
            .map_err(|_| api::Error::Unavailable)?;
            let schema = signed
                .as_ref()
                .or(f.contract.as_ref())
                .and_then(|c| library.get(c.base.split('@').next().unwrap_or_default()));
            // The model grew: a fresh proposal maps lines the signed contract does not, or names
            // tables it does not (an output signed before names keeps its own until signed).
            let proposal = match (&signed, schema) {
                (Some(signed), Some(schema)) => {
                    let taken = shared_names(&draft, &f.output, &[], &folder, &settings)
                        .map_err(|_| api::Error::Unavailable)?;
                    let p = proposed(&f.output, signed, schema, &central, &taken, &settings);
                    let had: BTreeSet<_> =
                        signed.line.iter().map(|l| (&l.part, &l.field)).collect();
                    (p.line.iter().any(|l| !had.contains(&(&l.part, &l.field)))
                        || p.table.len() != signed.table.len())
                    .then_some(p)
                }
                // Never signed: the contract the set-up's sign would carry, shown on the map
                // (it is signed with the set-up, not here).
                (None, _) => f.contract.clone(),
                _ => None,
            };
            let paused = snapshot
                .as_ref()
                .and_then(|s| s.faces.iter().find(|face| face.name == f.output))
                .and_then(|face| face.diagnostic.clone())
                .filter(|cause| cause.starts_with("contract "));
            outputs.push(kyubi_output_mapping::output_view(
                &f.output,
                signed.as_ref(),
                &f.fit,
                proposal.as_ref(),
                paused,
                schema,
                &central,
            ));
        }
        Ok(api::OutputContractsView { outputs })
    }

    /// Change one line of a signed contract, or sign Kyubi's proposal: reviewed against the
    /// contract in force (a stale change is refused), fit-checked (never one the output can't
    /// take), applied as the next version and kept where the host reads it.
    pub(crate) fn change_contract(
        &self,
        edit: &api::SetupEdit,
        by: &str,
    ) -> Result<(), api::Error> {
        let output = match edit {
            api::SetupEdit::ContractLine { output, .. }
            | api::SetupEdit::ContractLines { output, .. }
            | api::SetupEdit::ContractTable { output, .. }
            | api::SetupEdit::ContractLanguage { output, .. }
            | api::SetupEdit::ContractProposal { output } => output,
            _ => return Err(api::Error::InvalidRequest),
        };
        let view = self.contracts_view()?;
        let shown = view
            .outputs
            .iter()
            .find(|o| &o.output == output)
            .ok_or(api::Error::NotFound)?;
        let central = Central::shipped().map_err(|_| api::Error::Unavailable)?;
        let (library, settings) =
            kyubi_collector::output_contracts::library().map_err(|_| api::Error::Unavailable)?;
        let folder = kyubi_collector::output_contracts::folder(&self.config);
        let current = kyubi_collector::output_contracts::signed(
            folder.parent().unwrap_or(&folder),
            output,
            &settings,
        )
        .map_err(|_| api::Error::Unavailable)?
        .ok_or(api::Error::NotFound)?;
        let schema = library
            .get(current.base.split('@').next().unwrap_or_default())
            .ok_or(api::Error::Unavailable)?;
        let (_, draft) = self.setup_draft()?;
        let taken = shared_names(&draft, output, &[], &folder, &settings)
            .map_err(|_| api::Error::Unavailable)?;
        let proposed = match edit {
            api::SetupEdit::ContractLine { field, part, .. } => {
                kyubi_output_mapping::with_line(&current, field, part.as_deref(), by)
            }
            api::SetupEdit::ContractTable { table, name, .. } => {
                kyubi_output_mapping::with_table(&current, table, name, by)
            }
            api::SetupEdit::ContractLanguage { language, .. } => {
                let mut next = current.clone();
                next.language.clone_from(language);
                next
            }
            api::SetupEdit::ContractLines { lines, .. } => {
                if lines.is_empty() || lines.len() > settings.max_lines {
                    return Err(api::Error::InvalidRequest);
                }
                kyubi_output_mapping::with_lines(&current, lines, by)
            }
            api::SetupEdit::ContractProposal { .. } => {
                let shown = shown.proposal.as_ref().ok_or(api::Error::Conflict)?;
                let mut p = proposed(output, &current, schema, &central, &taken, &settings);
                if kyubi_output_mapping::contract_view(&p).digest != shown.digest {
                    return Err(api::Error::Conflict);
                }
                p.losses = current.losses.clone();
                p
            }
            _ => return Err(api::Error::InvalidRequest),
        };
        // A name another contract in the same database holds is refused, never shared.
        proposed.clash(&taken).map_err(|e| {
            tracing::info!("contract change for {output} refused: {e}");
            api::Error::InvalidRequest
        })?;
        let reviewed = Contract::review(Some(&current), proposed, schema, &central, &settings)
            .map_err(|e| {
                tracing::info!("contract change for {output} refused: {e}");
                api::Error::InvalidRequest
            })?;
        let target = self
            .output_fits(&draft)
            .map_err(|_| api::Error::Unavailable)?
            .into_iter()
            .find(|fit| &fit.output == output)
            .and_then(|fit| fit.target);
        if let Some(installed) = &target {
            if installed.edge_schema != schema.id {
                return Err(api::Error::Conflict);
            }
        } else {
            // With the package offline, the signed schema still permits removing optional
            // fields. Adding a mapping or renaming a table needs the installed target.
            if !reviewed.changed.is_empty() || !reviewed.renamed.is_empty() {
                return Err(api::Error::Unavailable);
            }
            if reviewed.removed.iter().any(|line| {
                schema
                    .field(&line.field)
                    .is_some_and(|field| field.required)
            }) {
                return Err(api::Error::InvalidRequest);
            }
        }
        let found = kyubi_output_mapping::fit(
            &held(&draft),
            target.as_ref(),
            schema,
            &reviewed.contract,
            &central,
        );
        if let Fit::CantTake(why) = &found {
            tracing::info!("contract change for {output} refused: can't take it: {why}");
            return Err(api::Error::InvalidRequest);
        }
        let (applied, change) =
            Contract::apply(Some(&current), reviewed, by).map_err(|_| api::Error::Conflict)?;
        keep(
            &folder,
            &self.sealer(),
            &settings,
            &[OutputFit {
                output: output.clone(),
                target,
                fit: found,
                contract: Some(applied),
            }],
            by,
        )
        .map_err(|e| {
            tracing::warn!("{e}");
            api::Error::Unavailable
        })?;
        tracing::info!(
            "contract {}@{} applied by {}: {:?} -> {}",
            change.output,
            change.version,
            change.by,
            change.before,
            change.after
        );
        Ok(())
    }

    /// Keep each output's contract where its host reads it (see [`keep`]).
    pub(crate) fn keep_contracts(&self, fits: &[OutputFit], by: &str) -> Result<(), String> {
        let settings = kyubi_output_mapping::Settings::shipped().map_err(|e| e.to_string())?;
        keep(
            &kyubi_collector::output_contracts::folder(&self.config),
            &self.sealer(),
            &settings,
            fits,
            by,
        )
    }

    /// Seal a signed map in the site's definitions log (before its file is kept), unless the
    /// latest sealed map of that output is this one already.
    fn sealer(&self) -> impl Fn(&Contract, &str) -> Result<(), String> + '_ {
        |contract, by| {
            let unsealed =
                |e: anyhow::Error| format!("the map of {} was not sealed: {e:#}", contract.output);
            let latest =
                kyubi_collector::output_records::signed_record(&self.config, &contract.output)
                    .map_err(unsealed)?;
            if latest.is_some_and(|r| r.digest == contract.digest()) {
                return Ok(());
            }
            kyubi_collector::output_records::seal_signed(&self.definitions, contract, by)
                .map_err(unsealed)
        }
    }
}

/// An output this draft leaves as it runs: it was running already and the person did not open
/// it for a change.
fn untouched(output: &api::DraftConnection, running: &BTreeSet<String>) -> bool {
    running.contains(&output.id) && !output.replaces
}

/// Kyubi's proposal for an output with a signed contract: the lines the model gives now, the
/// signed contract's table names kept as they are (a rename is the owner's change), and names
/// for the tables it does not name yet, clear of `taken`.
fn proposed(
    output: &str,
    signed: &Contract,
    schema: &kyubi_output_mapping::EdgeSchema,
    central: &Central,
    taken: &std::collections::BTreeMap<String, String>,
    settings: &kyubi_output_mapping::Settings,
) -> Contract {
    let mut p = Contract::propose(output, schema, central, None).clear_of(taken, settings);
    p.language.clone_from(&signed.language);
    p.version = signed.version.saturating_add(1);
    for t in &mut p.table {
        if let Some(kept) = signed.table.iter().find(|s| s.role == t.role) {
            kept.clone_into(t);
        }
    }
    p
}

/// The table names held by the other outputs of `draft` that write into the same database as
/// `output`: their contract decided earlier in this check (`decided`), else their signed one.
fn shared_names(
    draft: &api::SetupDraft,
    output: &str,
    decided: &[OutputFit],
    folder: &std::path::Path,
    settings: &kyubi_output_mapping::Settings,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let Some(me) = draft.outputs.iter().find(|o| o.id == output) else {
        return Ok(std::collections::BTreeMap::new());
    };
    let mut held = Vec::new();
    for other in draft.outputs.iter().filter(|o| o.id != output) {
        if !kyubi_output_mapping::same_database(
            (&me.adapter, &me.values),
            (&other.adapter, &other.values),
            &settings.names,
        ) {
            continue;
        }
        if let Some(c) = decided
            .iter()
            .find(|f| f.output == other.id)
            .and_then(|f| f.contract.clone())
        {
            held.push(c);
        } else if let Some(c) = kyubi_collector::output_contracts::signed(
            folder.parent().unwrap_or(folder),
            &other.id,
            settings,
        )
        .map_err(|e| format!("{e:#}"))?
        {
            held.push(c);
        }
    }
    Ok(kyubi_output_mapping::taken(&held))
}

/// Keep each output's contract in `folder`, with the loss the signer accepted recorded in it,
/// after `seal` has sealed it (the file is a cache of the sealed map: a file never precedes its
/// record; `seal` keeps no second record of a map already sealed). An unchanged contract is not
/// written again.
pub(crate) fn keep(
    folder: &std::path::Path,
    seal: &dyn Fn(&Contract, &str) -> Result<(), String>,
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
        // Sealed first, even when the file already holds it: a map kept before maps were sealed
        // gets its record when it is signed again.
        seal(&contract, by)?;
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

    #[test]
    fn a_running_output_the_draft_does_not_open_is_untouched_and_gets_no_first_map() {
        let output = |id: &str, replaces: bool| -> api::DraftConnection {
            serde_json::from_value(serde_json::json!({
                "id": id, "adapter": "example-postgres", "version": "1.0.0",
                "values": {}, "secrets": {}, "points": [], "found": [], "test": null,
                "replaces": replaces
            }))
            .unwrap()
        };
        let running: BTreeSet<String> = ["example-db".to_owned()].into();
        assert!(untouched(&output("example-db", false), &running));
        // Opened for a change, or new in this draft: the sign handles its map.
        assert!(!untouched(&output("example-db", true), &running));
        assert!(!untouched(&output("example-live", false), &running));
    }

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
            direction: kyubi_output_mapping::Direction::Out,
            languages: Vec::new(),
            language: None,
            version: 1,
            base: "sql-context@2".into(),
            losses: BTreeSet::new(),
            line: vec![],
            table: vec![],
        };
        let loses = OutputFit {
            target: None,
            output: "test-db".into(),
            fit: Fit::Loses(["relationship".to_owned()].into()),
            contract: Some(contract),
        };
        assert_eq!(loses.line(), "test-db: loses relationship");
        let sealed = std::sync::Mutex::new(Vec::new());
        let seal = |c: &Contract, by: &str| {
            let mut sealed = sealed.lock().unwrap();
            if sealed.last().is_none_or(|(d, _)| d != &c.digest()) {
                sealed.push((c.digest(), by.to_owned()));
            }
            Ok(())
        };
        keep(
            &folder,
            &seal,
            &settings,
            std::slice::from_ref(&loses),
            "alice",
        )
        .unwrap();
        let kept = kyubi_collector::output_contracts::signed(dir.path(), "test-db", &settings)
            .unwrap()
            .unwrap();
        assert_eq!(kept.losses, ["relationship".to_owned()].into());
        // Kept again unchanged: the file is not rewritten.
        let path = folder.join("test-db.json");
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        keep(
            &folder,
            &seal,
            &settings,
            std::slice::from_ref(&loses),
            "alice",
        )
        .unwrap();
        // Sealed once, before the file, and not again when unchanged.
        assert_eq!(
            sealed.lock().unwrap().as_slice(),
            [(kept.digest(), "alice".to_owned())]
        );
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            before
        );
        // An output whose card says nothing is kept with no contract: it runs as before.
        let unknown = OutputFit {
            target: None,
            output: "other".into(),
            fit: Fit::Unknown,
            contract: None,
        };
        keep(&folder, &seal, &settings, &[unknown], "alice").unwrap();
        assert!(!folder.join("other.json").exists());
    }

    #[test]
    fn an_output_that_cannot_take_the_model_says_why_in_one_line() {
        let f = OutputFit {
            target: None,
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
