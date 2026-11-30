//! The fit check at Check and sign (docs/designs/output-mapping.md): for each output the draft
//! signs, does it take everything the model holds, lose parts (signed, the loss recorded in its
//! contract), or can't it take it (refused)? On a good sign each output's contract is kept where
//! its host reads it, so every later b        if let Some(pin) = contract
            .format
            .as_ref()
            .filter(|pin| before.as_ref().and_then(|b| b.format.as_ref()) != Some(*pin))
        {
            let record = kyubi_collector::output_contracts::pinned_record(pin)
                .map_err(|e| format!("the format of {} was not sealed: {e}", f.output))?;
            kyubi_collector::output_contracts::seal_profile(log, &record)
                .map_err(|e| format!("the format of {} was not sealed: {e:#}", f.output))?;
        }
atch is checked against the target.
use super::Ports;
use kyubi_adapter_contract::operations::StatusRead as _;
use kyubi_engine_api as api;
use kyubi_output_mapping::{Central, Contract, Fit, Target, fit};
use std::collections::BTreeSet;

/// One output's fit and the contract it would be signed with.
pub(crate) struct OutputFit {
    /// The output (connection) name.
    pub output: String,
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
                    fit: Fit::Unknown,
                    contract: None,
                });
                continue;
            }
            // The format the output writes under, as its contract pins it (hole 60).
            let format = artifacts
                .iter()
                .find(|(p, _)| p.manifest.id == output.adapter)
                .map(|(p, _)| {
                    kyubi_collector::output_contracts::format_record(
                        &p.manifest.compatibility,
                        output
                            .values
                            .get(kyubi_adapter_contract::adapter_versions::FORMAT)
                            .map(String::as_str),
                    )
                })
                .transpose()
                .map_err(|e| format!("{}: {e}", output.id))?
                .flatten()
                .as_ref()
                .map(kyubi_collector::output_contracts::pin_of);
            let contract = match before {
                // Signed on this very edge schema (its version and fingerprint): kept, pinning
                // the format the output writes now (a new version when that changed).
                Some(c) if c.base == schema.cite() && c.fingerprint == schema.fingerprint() => {
                    c.pinning(format)
                }
                previous => {
                    // Readable table names; a suffix only where another output in the same
                    // database already holds the name (earlier in this draft, or signed).
                    let taken = shared_names(draft, &output.id, &out, &folder, &settings)?;
                    let mut c = Contract::propose(&output.id, schema, &central, None)
                        .clear_of(&taken, &settings)
                        .pinning(format);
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
                    let launch = self.output_launch(output)?;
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
        let signed = kyubi_collector::output_contracts::signed(
            folder.parent().unwrap_or(&folder),
            output,
            &settings,
        )
        .map_err(|_| api::Error::Unavailable)?;
        let is_signed = signed.is_some();
        let base = signed
            .or_else(|| shown.contract.clone())
            .ok_or(api::Error::NotFound)?;
        // Only the exact edge-schema version it was signed on: a contract on another version
        // shows what to do (sign it again) instead of a preview on a version it was not
        // signed on.
        let schema = match kyubi_collector::output_contracts::current_schema(
            &library, &base.base, output, is_signed,
        ) {
            Ok(schema) => schema,
            Err(why) => {
                tracing::info!("Will send at {output}: {}", why.details());
                return Ok(api::OutputPreviewView {
                    output: output.to_owned(),
                    fit: kyubi_output_mapping::fit_view(&shown.fit),
                    items: Vec::new(),
                    more: 0,
                    at_ms: None,
                    unavailable: Some(why.to_string()),
                });
            }
        };
        let schema = &schema;
        let contract = kyubi_output_mapping::unsigned(&base, lines, schema, &central, &settings)
            .map_err(|e| {
                tracing::info!("Will send at {output} refused: {e}");
                api::Error::InvalidRequest
            })?;
        let target = kyubi_output_mapping::Target {
            accepts: central.groups().iter().map(|g| g.name.clone()).collect(),
            style: schema.style.clone(),
            edge_schema: schema.id.clone(),
        };
        let fit = kyubi_output_mapping::fit_view(&kyubi_output_mapping::fit(
            &held(&draft),
            Some(&target),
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
                    let launch = self.output_launch(output)?;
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

    /// The running launch of one configured output, checked alone as its host checks it
    /// (its credentials are checked when its package opens): another output that cannot
    /// start never stops this one's view.
    fn output_launch(
        &self,
        output: &str,
    ) -> anyhow::Result<kyubi_config::installed_sources::Launch> {
        kyubi_collector::output_checks::launch(&self.config, output)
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
            // The exact edge-schema version the contract was signed on; a contract on another
            // version says to re-sign, and gets no proposal on a version it was not signed on.
            let exact = signed.as_ref().or(f.contract.as_ref()).map(|c| {
                kyubi_collector::output_contracts::current_schema(
                    &library,
                    &c.base,
                    &f.output,
                    signed.is_some(),
                )
            });
            let resign = match &exact {
                Some(Err(why)) => {
                    tracing::info!("contract of {}: {}", f.output, why.details());
                    Some(why.to_string())
                }
                _ => None,
            };
            let schema = exact.and_then(Result::ok);
            let schema = schema.as_ref();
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
            let face = snapshot
                .as_ref()
                .and_then(|s| s.faces.iter().find(|face| face.name == f.output));
            let paused = resign.or_else(|| {
                face.and_then(|face| face.diagnostic.clone())
                    .filter(|cause| cause.starts_with("contract "))
            });
            let unchecked = face
                .map(|face| {
                    face.unchecked
                        .iter()
                        .map(|u| api::UncheckedFieldView {
                            field: u.name.clone(),
                            why: match u.source {
                                kyubi_adapter_contract::adapter_sink::DescribedSource::Created => {
                                    api::UncheckedWhy::Created
                                }
                                _ => api::UncheckedWhy::SelfMade,
                            },
                        })
                        .collect()
                })
                .unwrap_or_default();
            outputs.push(kyubi_output_mapping::output_view(
                &f.output,
                signed.as_ref(),
                &f.fit,
                proposal.as_ref(),
                kyubi_output_mapping::Checked { paused, unchecked },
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
        let (output, line, table, many) = match edit {
            api::SetupEdit::ContractLine {
                output,
                field,
                part,
            } => (output, Some((field.as_str(), part.as_deref())), None, None),
            api::SetupEdit::ContractLines { output, lines } => {
                (output, None, None, Some(lines.as_slice()))
            }
            api::SetupEdit::ContractProposal { output } => (output, None, None, None),
            api::SetupEdit::ContractTable {
                output,
                table,
                name,
            } => (output, None, Some((table.as_str(), name.as_str())), None),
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
        // A line edit or a proposal on a contract signed on another edge-schema version is
        // refused: it is re-signed first (its view says so).
        let schema = kyubi_collector::output_contracts::current_schema(
            &library,
            &current.base,
            output,
            true,
        )
        .map_err(|e| {
            tracing::info!("contract change for {output} refused: {}", e.details());
            api::Error::Conflict
        })?;
        let schema = &schema;
        let (_, draft) = self.setup_draft()?;
        let taken = shared_names(&draft, output, &[], &folder, &settings)
            .map_err(|_| api::Error::Unavailable)?;
        let proposed = match (line, table) {
            (Some((field, part)), _) => kyubi_output_mapping::with_line(&current, field, part, by),
            (None, Some((role, name))) => {
                kyubi_output_mapping::with_table(&current, role, name, by)
            }
            (None, None) if many.is_some() => {
                let changes = many.unwrap_or_default();
                if changes.is_empty() || changes.len() > settings.max_lines {
                    return Err(api::Error::InvalidRequest);
                }
                kyubi_output_mapping::with_lines(&current, changes, by)
            }
            (None, None) => {
                let shown = shown.proposal.as_ref().ok_or(api::Error::Conflict)?;
                let mut p = proposed(output, &current, schema, &central, &taken, &settings);
                if kyubi_output_mapping::contract_view(&p).digest != shown.digest {
                    return Err(api::Error::Conflict);
                }
                p.losses = current.losses.clone();
                p
            }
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
        let target = kyubi_output_mapping::Target {
            accepts: central.groups().iter().map(|g| g.name.clone()).collect(),
            style: schema.style.clone(),
            edge_schema: schema.id.clone(),
        };
        let found = kyubi_output_mapping::fit(
            &held(&draft),
            Some(&target),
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
            &settings,
            &[OutputFit {
                output: output.clone(),
                fit: found,
                contract: Some(applied),
            }],
            by,
            &self.definitions,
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
            &settings,
            fits,
            by,
            &self.definitions,
        )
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

/// Keep each output's contract in `folder`, with the loss the signer accepted recorded in it.
/// An unchanged contract is not written again. A format a contract pins that the contract it
/// replaces did not is sealed in the definitions log (`log`, record kind 42) before the contract
/// is kept, so every batch written under it is answered by the log.
pub(crate) fn keep(
    folder: &std::path::Path,
    settings: &kyubi_output_mapping::Settings,
    fits: &[OutputFit],
    by: &str,
    log: &kyubi_collector::definitions_log::Writing,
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
        if let Some(pin) = contract
            .format
            .as_ref()
            .filter(|pin| before.as_ref().and_then(|b| b.format.as_ref()) != Some(*pin))
        {
            let record = kyubi_collector::output_contracts::pinned_record(pin)
                .map_err(|e| format!("the format of {} was not sealed: {e}", f.output))?;
            kyubi_collector::output_contracts::seal_profile(log, &record)
                .map_err(|e| format!("the format of {} was not sealed: {e:#}", f.output))?;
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
        // No format pinned: nothing is sealed, so the log is never opened.
        let log = kyubi_collector::definitions_log::Writing::definitions(&dir.path().join("channels.toml"));
        let folder = dir.path().join(kyubi_collector::output_contracts::FOLDER);
        let settings = kyubi_output_mapping::Settings::shipped().unwrap();
        let contract = Contract {
            output: "test-db".into(),
            direction: kyubi_output_mapping::Direction::Out,
            version: 1,
            base: "sql-context@2".into(),
            fingerprint: String::new(),
            format: None,
            losses: BTreeSet::new(),
            line: vec![],
            table: vec![],
        };
        let loses = OutputFit {
            output: "test-db".into(),
            fit: Fit::Loses(["relationship".to_owned()].into()),
            contract: Some(contract),
        };
        assert_eq!(loses.line(), "test-db: loses relationship");
        keep(&folder, &settings, std::slice::from_ref(&loses), "alice", &log).unwrap();
        let kept = kyubi_collector::output_contracts::signed(dir.path(), "test-db", &settings)
            .unwrap()
            .unwrap();
        assert_eq!(kept.losses, ["relationship".to_owned()].into());
        // Kept again unchanged: the file is not rewritten.
        let path = folder.join("test-db.json");
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        keep(&folder, &settings, std::slice::from_ref(&loses), "alice", &log).unwrap();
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
        keep(&folder, &settings, &[unknown], "alice", &log).unwrap();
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
