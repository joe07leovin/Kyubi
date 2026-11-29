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
    /// The contract to keep; none for an output whose card says nothing about what it carries.
    pub contract: Option<Contract>,
    /// Lines of the signed contract the proposal has no place for: shown with it, never dropped
    /// silently.
    pub dropped: Vec<kyubi_output_mapping::Line>,
    /// Why the signed contract could not be moved onto the newer schema (so Kyubi proposes
    /// afresh), when it could not.
    pub dropped_why: Option<String>,
    /// The digest of the version in force this fit was made against: a sign is refused as
    /// stale when another one was signed meanwhile.
    pub reviewed: Option<String>,
    /// Why the output is held, when it is: this signing is its way out, recorded with it.
    pub recovers: Option<String>,
}

impl OutputFit {
    /// A fit with no contract to keep.
    pub(crate) fn none(output: &str, fit: Fit) -> Self {
        Self {
            output: output.to_owned(),
            fit,
            contract: None,
            dropped: Vec::new(),
            dropped_why: None,
            reviewed: None,
            recovers: None,
        }
    }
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
        let store = kyubi_collector::output_contracts::Store::of(&self.config);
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
                out.push(OutputFit::none(&output.id, Fit::Unknown));
                continue;
            };
            let schema = library
                .get(&target.edge_schema)
                .ok_or_else(|| format!("{}: no edge schema {}", output.id, target.edge_schema))?;
            let before = kyubi_collector::output_contracts::signed(&store, &output.id)
                .map_err(|e| format!("{e:#}"))?;
            // Held: its versions after `before` do not replay; signing again over `before` is
            // the way out, with this reason recorded.
            let recovers = kyubi_collector::output_contracts::held(&store, &output.id)
                .map_err(|e| format!("{e:#}"))?;
            if before.is_none() && recovers.is_none() && untouched(output, &running) {
                // It keeps delivering as it did; its first map is signed on its own page.
                out.push(OutputFit::none(&output.id, Fit::Unknown));
                continue;
            }
            // A contract on an older version this one replaces is moved onto it line by line
            // (a proposal the person signs); one that cannot be moved starts afresh, with why,
            // and the person's own lines are shown as dropped.
            let next = kyubi_collector::output_contracts::next_version(&store, &output.id)
                .map_err(|e| format!("{e:#}"))?;
            let moved = before
                .as_ref()
                .filter(|c| !schema.is_cited_by(&c.base))
                .map(|c| resign_onto(&store, &library, &central, c, schema, next));
            let (resigned, why_not) = match moved {
                Some(Ok(r)) => (Some(r), None),
                Some(Err(why)) => (None, Some(why)),
                None => (None, None),
            };
            // A field whose type changes cannot be taken by a target that keeps one type per
            // field once made (fixed_type_styles: a database table): that re-sign waits for a
            // new versioned table (hole 46), said, never applied in place.
            let waits = resigned
                .as_ref()
                .filter(|r| r.needs_new_target(schema, &settings))
                .map(|r| r.retyped.clone())
                .unwrap_or_default();
            let dropped_lines = resigned
                .as_ref()
                .map(|r| r.dropped.clone())
                .unwrap_or_default();
            let reviewed = before.as_ref().map(Contract::digest);
            let (contract, dropped) = match (before, resigned) {
                (Some(c), _) if schema.is_cited_by(&c.base) && recovers.is_none() => {
                    (c, Vec::new())
                }
                (_, Some(resigned)) => (resigned.contract, dropped_lines),
                (previous, None) => {
                    // Readable table names; a suffix only where another output in the same
                    // database already holds the name (earlier in this draft, or signed).
                    let taken = shared_names(draft, &output.id, &out, &store, &settings)?;
                    let mut c = Contract::propose(&output.id, schema, &central, None)
                        .clear_of(&taken, &settings);
                    c.version = next;
                    // What the person had that the fresh proposal does not carry.
                    let lost = previous
                        .map(|p| {
                            p.line
                                .iter()
                                .filter(|l| !c.line.contains(l))
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default();
                    (c, lost)
                }
            };
            let found = if waits.is_empty() {
                fit(&held, Some(&target), schema, &contract, &central)
            } else {
                Fit::CantTake(format!(
                    "moving to {} changes the type of {} on a table that exists; that needs a new versioned table first (hole 46)",
                    schema.cite(),
                    waits
                        .iter()
                        .map(|r| format!("{} ({} to {})", r.field, r.was, r.now))
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            };
            out.push(OutputFit {
                output: output.id.clone(),
                fit: found,
                contract: Some(contract),
                dropped,
                dropped_why: why_not,
                reviewed,
                recovers,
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
        let store = kyubi_collector::output_contracts::Store::of(&self.config);
        let base = kyubi_collector::output_contracts::signed(&store, output)
            .map_err(|_| api::Error::Unavailable)?
            .or_else(|| shown.contract.clone())
            .ok_or(api::Error::NotFound)?;
        let schema = &kyubi_collector::output_contracts::schema_of(&store, &library, &base.base)
            .map_err(|_| api::Error::Unavailable)?;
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
        let store = kyubi_collector::output_contracts::Store::of(&self.config);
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
            let signed = kyubi_collector::output_contracts::signed(&store, &f.output)
                .map_err(|_| api::Error::Unavailable)?;
            let held_why = kyubi_collector::output_contracts::held(&store, &f.output)
                .map_err(|_| api::Error::Unavailable)?;
            // Moving onto a newer schema (a re-sign, or a fresh proposal where it cannot be
            // moved), or signing again over a held output: the set-up fit's contract is the
            // proposal, shown with the lines it has no place for and why.
            let moving = match (&signed, &f.contract) {
                (Some(s), Some(p)) => p.base != s.base || held_why.is_some(),
                _ => false,
            };
            let shown = if moving {
                f.contract.as_ref()
            } else {
                signed.as_ref().or(f.contract.as_ref())
            };
            let schema = shown.and_then(|c| {
                kyubi_collector::output_contracts::schema_of(&store, &library, &c.base).ok()
            });
            let schema = schema.as_ref();
            // The model grew: a fresh proposal maps lines the signed contract does not, or names
            // tables it does not (an output signed before names keeps its own until signed).
            let proposal = match (&signed, schema) {
                (Some(_), Some(_)) if moving => f.contract.clone(),
                (Some(signed), Some(schema)) => {
                    let taken = shared_names(&draft, &f.output, &[], &store, &settings)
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
            let mut view = kyubi_output_mapping::output_view(
                &f.output,
                signed.as_ref(),
                &f.fit,
                proposal.as_ref(),
                held_why.or(paused),
                schema,
                &central,
            );
            view.dropped = f
                .dropped
                .iter()
                .map(|l| api::ContractLine {
                    part: l.part.clone(),
                    field: l.field.clone(),
                    by: l.by.clone(),
                })
                .collect();
            view.dropped_why.clone_from(&f.dropped_why);
            outputs.push(view);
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
        let mut earlier = None;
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
            api::SetupEdit::ContractVersion { output, version } => {
                earlier = Some(*version);
                (output, None, None, None)
            }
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
        let store = kyubi_collector::output_contracts::Store::of(&self.config);
        let current = kyubi_collector::output_contracts::signed(&store, output)
            .map_err(|_| api::Error::Unavailable)?
            .ok_or(api::Error::NotFound)?;
        // An earlier version signed again: its own lines and the exact schema it was signed on,
        // from the definitions log (the master copy).
        let again = match earlier {
            Some(version) => Some(
                store
                    .sealed()
                    .map_err(|_| api::Error::Unavailable)?
                    .version(output, version)
                    .cloned()
                    .ok_or(api::Error::NotFound)?,
            ),
            None => None,
        };
        let schema = kyubi_collector::output_contracts::schema_of(
            &store,
            &library,
            again.as_ref().map_or(&current.base, |c| &c.base),
        )
        .map_err(|e| {
            tracing::info!("contract of {output} cannot be changed: {e:#}");
            api::Error::Unavailable
        })?;
        // Kyubi's proposal for a contract on a version a newer one replaces is the re-sign onto
        // it, refused while it would change a column type on a table that exists (hole 46).
        let proposing = again.is_none() && line.is_none() && table.is_none() && many.is_none();
        let newer = library
            .successor(&current.base)
            .filter(|n| proposing && !n.is_cited_by(&current.base))
            .cloned();
        let next = kyubi_collector::output_contracts::next_version(&store, output)
            .map_err(|_| api::Error::Unavailable)?;
        let resign = newer
            .as_ref()
            .map(|n| resign_onto(&store, &library, &central, &current, n, next));
        if let (Some(Ok(r)), Some(n)) = (&resign, &newer)
            && r.needs_new_target(n, &settings)
        {
            tracing::info!(
                "re-sign of {output} onto {} waits for a versioned table",
                n.cite()
            );
            return Err(api::Error::Conflict);
        }
        let resign = resign.and_then(Result::ok);
        let schema = newer.as_ref().unwrap_or(&schema);
        let (_, draft) = self.setup_draft()?;
        let taken = shared_names(&draft, output, &[], &store, &settings)
            .map_err(|_| api::Error::Unavailable)?;
        let proposed = match (line, table) {
            _ if again.is_some() => again.clone().ok_or(api::Error::NotFound)?,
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
                let mut p = match &resign {
                    Some(r) => r.contract.clone(),
                    None => proposed(output, &current, schema, &central, &taken, &settings),
                };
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
            &store,
            &settings,
            &[OutputFit {
                output: output.clone(),
                fit: found,
                contract: Some(applied),
                dropped: Vec::new(),
                dropped_why: None,
                // Reviewed against the version read above; a sign meanwhile makes it stale.
                reviewed: Some(current.digest()),
                recovers: kyubi_collector::output_contracts::held(&store, output)
                    .map_err(|_| api::Error::Unavailable)?,
            }],
            by,
            &self.definitions,
            (self.now)().get(),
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
            &kyubi_collector::output_contracts::Store::of(&self.config),
            &settings,
            fits,
            by,
            &self.definitions,
            (self.now)().get(),
        )
    }
}

/// A signed contract moved onto `newer` line by line, as version `next`: the re-sign proposal.
///
/// # Errors
/// Why it cannot be moved (its own version no longer reads, or `newer` does not replace it):
/// Kyubi proposes afresh then, and says why.
fn resign_onto(
    store: &kyubi_collector::output_contracts::Store,
    library: &kyubi_output_mapping::Library,
    central: &Central,
    signed: &Contract,
    newer: &kyubi_output_mapping::EdgeSchema,
    next: u32,
) -> Result<kyubi_output_mapping::Resign, String> {
    let old = kyubi_collector::output_contracts::schema_of(store, library, &signed.base)
        .map_err(|e| format!("{e:#}"))?;
    let mut r = signed
        .resign(&old, newer, central)
        .map_err(|e| e.to_string())?;
    r.contract.version = next;
    Ok(r)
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
    store: &kyubi_collector::output_contracts::Store,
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
        } else if let Some(c) = kyubi_collector::output_contracts::signed(store, &other.id)
            .map_err(|e| format!("{e:#}"))?
        {
            held.push(c);
        }
    }
    Ok(kyubi_output_mapping::taken(&held))
}

/// Keep the contracts of a sign, all or none: each is pinned to the exact schema it is signed
/// on, reviewed against the version in force its fit was made on (a sign meanwhile makes it
/// stale: nothing of this sign is kept), and sealed in the definitions log `log` in one append
/// (the log gives each its version number), then cached where its host reads it. A held output
/// is signed over its last good version, its reason recorded. A contract equal to the one in
/// force is not signed again.
pub(crate) fn keep(
    store: &kyubi_collector::output_contracts::Store,
    _settings: &kyubi_output_mapping::Settings,
    fits: &[OutputFit],
    by: &str,
    log: &kyubi_collector::definitions_log::Writing,
    at_ms: i64,
) -> Result<(), String> {
    let wanted: Vec<&OutputFit> = fits.iter().filter(|f| f.contract.is_some()).collect();
    if wanted.is_empty() {
        return Ok(());
    }
    let (library, _) =
        kyubi_collector::output_contracts::library().map_err(|e| format!("{e:#}"))?;
    let mut prepared = Vec::new();
    for f in &wanted {
        let Some(proposed) = &f.contract else {
            continue;
        };
        let mut contract = proposed.clone();
        if let Fit::Loses(parts) = &f.fit {
            contract.losses = parts.clone();
        }
        let schema = kyubi_collector::output_contracts::schema_of(store, &library, &contract.base)
            .map_err(|e| format!("nothing kept: the contract of {} {e:#}", f.output))?;
        contract.base = schema.pin();
        prepared.push((contract, schema, *f));
    }
    let signings: Vec<_> = prepared
        .iter()
        .map(
            |(contract, schema, f)| kyubi_collector::output_contracts::Signing {
                contract,
                schema,
                reviewed: f.reviewed.clone(),
                recovers: f.recovers.clone(),
            },
        )
        .collect();
    let sealed = kyubi_collector::output_contracts::seal_signed(log, store, &signings, by, at_ms)
        .map_err(|e| format!("nothing of this sign was kept: {e:#}"))?;
    for (contract, (_, _, f)) in sealed.iter().zip(&prepared) {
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
        let config = dir.path().join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]
id = \"edge-test\"
state_dir = {:?}
",
                dir.path().join("state")
            ),
        )
        .unwrap();
        let log = kyubi_collector::definitions_log::Writing::definitions(&config);
        let store = kyubi_collector::output_contracts::Store::at(&config, dir.path());
        let folder = store.folder();
        let settings = kyubi_output_mapping::Settings::shipped().unwrap();
        let contract = Contract {
            output: "test-db".into(),
            direction: kyubi_output_mapping::Direction::Out,
            version: 1,
            base: "sql-context@2".into(),
            losses: BTreeSet::new(),
            line: vec![],
            table: vec![],
        };
        let loses = OutputFit {
            output: "test-db".into(),
            fit: Fit::Loses(["relationship".to_owned()].into()),
            contract: Some(contract),
            dropped: Vec::new(),
            dropped_why: None,
            reviewed: None,
            recovers: None,
        };
        assert_eq!(loses.line(), "test-db: loses relationship");
        keep(
            &store,
            &settings,
            std::slice::from_ref(&loses),
            "alice",
            &log,
            1,
        )
        .unwrap();
        let kept = kyubi_collector::output_contracts::signed(&store, "test-db")
            .unwrap()
            .unwrap();
        assert_eq!(kept.losses, ["relationship".to_owned()].into());
        // Signed in the definitions log, pinned to the exact schema it was signed on.
        let sealed = kyubi_collector::output_contracts::replay(&config, &settings).unwrap();
        let version = sealed.version("test-db", 1).unwrap();
        assert!(
            version.base.starts_with("sql-context@2#"),
            "{}",
            version.base
        );
        assert_eq!(&kept, version);
        // Kept again unchanged: the file is not rewritten.
        let path = folder.join("test-db.json");
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        keep(
            &store,
            &settings,
            std::slice::from_ref(&loses),
            "alice",
            &log,
            1,
        )
        .unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            before
        );
        // An output whose card says nothing is kept with no contract: it runs as before.
        let unknown = OutputFit {
            output: "other".into(),
            fit: Fit::Unknown,
            contract: None,
            dropped: Vec::new(),
            dropped_why: None,
            reviewed: None,
            recovers: None,
        };
        keep(&store, &settings, &[unknown], "alice", &log, 2).unwrap();
        assert!(!folder.join("other.json").exists());
    }

    #[test]
    fn an_output_that_cannot_take_the_model_says_why_in_one_line() {
        let f = OutputFit {
            output: "test-db".into(),
            fit: Fit::CantTake("needs reading.value; none mapped".into()),
            contract: None,
            dropped: Vec::new(),
            dropped_why: None,
            reviewed: None,
            recovers: None,
        };
        assert_eq!(
            f.line(),
            "test-db: can't take it: needs reading.value; none mapped"
        );
    }
}
