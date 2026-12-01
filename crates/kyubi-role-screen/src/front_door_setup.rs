//! The set-up draft behind the front door's set-up port: one draft for the site being set up,
//! held by the engine in its state folder, never in the browser. Every edit is reviewed on the
//! draft it was made on (a stale view is refused, as for mapping) and stored by an engine-owned
//! job after its access record is sealed. Nothing here touches the running configuration.
use super::{Ports, Work, sha};
use async_trait::async_trait;
use kyubi_engine_api as api;
use sha2::{Digest as _, Sha256};
use std::path::PathBuf;
use std::sync::Arc;

/// The set-up draft's purpose label at rest.
const DRAFT_FILE: &str = "setup-draft";

/// The one engine-owned resource name a draft edit is made on.
const DRAFT: &str = "setup-draft";

/// What a test or browse of one connection found and the readings it saw.
type Tried = (Vec<api::FoundPoint>, Vec<api::SeenReading>);

/// The settings owner of the site's schema, naming and dictionary packs.
const SCHEMA_OWNER: &str = "kyubi-schema";

impl Ports {
    /// Where whole-site Ask jobs are kept, so a set-up edit can be tied to one.
    pub(crate) fn offer_site_asks(&self, asks: Arc<crate::site_setup_ask::SiteAsks>) {
        // Set once at the composition root; a second offer keeps the first.
        if self.site_asks.set(asks).is_err() {
            tracing::warn!("whole-site Ask was offered twice; the first stays");
        }
    }

    fn setup_path(&self) -> PathBuf {
        kyubi_collector::state::dir(&self.config).join("setup-draft.json")
    }

    /// The stored draft and its digest; an untouched site has the empty draft.
    pub(crate) fn setup_draft(&self) -> Result<(api::Digest, api::SetupDraft), api::Error> {
        // A draft at rest: encrypted when the site encrypts.
        let read = std::fs::read(self.setup_path())
            .and_then(|bytes| kyubi_collector::at_rest::open_file(DRAFT_FILE, bytes));
        let draft = match read {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
                tracing::warn!("the set-up draft cannot be read: {e}");
                api::Error::Unavailable
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => api::SetupDraft::default(),
            Err(e) => {
                tracing::warn!("the set-up draft cannot be read: {e}");
                return Err(api::Error::Unavailable);
            }
        };
        let bytes = serde_json::to_vec(&draft).map_err(|_| api::Error::Unavailable)?;
        Ok((sha(&bytes), draft))
    }

    pub(crate) fn setup_view(&self) -> Result<api::SetupDraftView, api::Error> {
        let (view, draft) = self.setup_draft()?;
        let replaces: std::collections::BTreeSet<_> = draft
            .sources
            .iter()
            .chain(&draft.outputs)
            .filter(|connection| connection.replaces)
            .map(|connection| connection.id.as_str())
            .collect();
        let active = if replaces.is_empty() {
            None
        } else {
            self.setup_active(&replaces).ok()
        };
        Ok(api::SetupDraftView {
            view,
            draft,
            active,
        })
    }

    fn setup_active(
        &self,
        replaces: &std::collections::BTreeSet<&str>,
    ) -> Result<api::SetupActive, api::Error> {
        use kyubi_adapter_contract::connection_setup::SetupValueKind;
        let active =
            kyubi_base::connections::exported(&self.config).map_err(|_| api::Error::Unavailable)?;
        let packages = self.packages()?;
        let connections = active
            .connections
            .into_iter()
            .filter(|connection| replaces.contains(connection.id.as_str()))
            .filter_map(|connection| {
                let package = packages
                    .iter()
                    .find(|p| p.id == connection.adapter && p.version == connection.version)?;
                let values = package
                    .setup
                    .fields
                    .iter()
                    .filter(|field| !matches!(field.kind, SetupValueKind::Reference))
                    .filter_map(|field| {
                        connection
                            .settings
                            .values
                            .get(&field.id)
                            .map(|value| (field.id.clone(), value.clone()))
                    })
                    .collect();
                let points = connection
                    .channels
                    .into_iter()
                    .map(|channel| channel.address)
                    .collect();
                Some((connection.id, api::SetupActiveConnection { values, points }))
            })
            .collect();
        Ok(api::SetupActive {
            revision: active.expected,
            connections,
        })
    }

    /// The texts of the schema packs a person uploaded for this site.
    fn company_packs(&self, limit: std::num::NonZeroUsize) -> Result<Vec<String>, api::Error> {
        kyubi_context::schema_pack::company_texts(
            &kyubi_collector::state::schema_packs_dir(&self.config),
            limit,
        )
        .map_err(|e| {
            tracing::warn!("the uploaded schema packs cannot be read: {e}");
            api::Error::Unavailable
        })
    }

    /// Check a schema pack a person wants to upload against the shipped and uploaded packs: its
    /// id when a site can use it, else why not. Nothing is kept.
    pub(super) fn schema_check(&self, text: &str) -> Result<api::SchemaCheck, api::Error> {
        let channels = kyubi_collector::workspace::load(&self.config).map_err(|e| {
            tracing::warn!("the schema packs cannot be read: {e}");
            api::Error::Unavailable
        })?;
        let directory = channels
            .context_choice(&self.config)
            .directory
            .ok_or(api::Error::NotFound)?;
        let limit = kyubi_collector::settings::bootstrap()
            .runtime
            .runtime_input_max_bytes;
        let company = self.company_packs(limit)?;
        Ok(
            match kyubi_schema_choices::check_upload(&directory, &company, text, limit) {
                Ok(id) => api::SchemaCheck {
                    id: Some(id),
                    problem: None,
                },
                Err(problem) => api::SchemaCheck {
                    id: None,
                    problem: Some(
                        problem
                            .chars()
                            .take(self.screens.cell_bytes.get())
                            .collect(),
                    ),
                },
            },
        )
    }

    /// A schema pack's structure and one sample signal as published, from the configured schema
    /// folder and the box's own captured defaults (same crate as the simulated front door).
    pub(super) fn schema_preview(
        &self,
        pack: &str,
        levels: Option<&[String]>,
        _site: Option<&str>,
    ) -> Result<api::SchemaPreview, api::Error> {
        let channels = kyubi_collector::workspace::load(&self.config).map_err(|e| {
            tracing::warn!("the schema preview cannot be read: {e}");
            api::Error::Unavailable
        })?;
        let selection = channels.context_choice(&self.config);
        let directory = selection.directory.clone().ok_or(api::Error::NotFound)?;
        let limit = kyubi_collector::settings::bootstrap()
            .runtime
            .runtime_input_max_bytes;
        // The topic and the message carry the site new records are sealed under: the approved
        // `[edge] site` when one is set, else the box's own edge id; never a display name the
        // records would not carry. One source for both.
        let site_id = channels
            .site
            .clone()
            .map(|site| site.to_string())
            .or_else(|| channels.edge_id(None).ok().map(|id| id.to_string()));
        let company = self.company_packs(limit)?;
        kyubi_schema_choices::preview(
            &directory,
            &company,
            pack,
            levels,
            site_id.as_deref(),
            &selection.defaults,
            limit,
        )
        .map_err(|e| {
            tracing::info!("no schema preview for {pack}: {e}");
            api::Error::Refused(api::Reason::SetupValueInvalid)
        })
    }

    /// The schema packs a site can keep its context in: every selectable pack in the configured
    /// schema folder, each with its levels and how a value is named, and which one is in use.
    pub(crate) fn setup_choices(
        &self,
        budget: api::ReadBudget,
    ) -> Result<api::SetupChoices, api::Error> {
        let unavailable = |e: &dyn std::fmt::Display| {
            tracing::warn!("the set-up choices cannot be read: {e}");
            api::Error::Unavailable
        };
        let channels =
            kyubi_collector::workspace::load(&self.config).map_err(|e| unavailable(&e))?;
        let collector = channels.edge_id(None).ok().map(|e| e.to_string());
        let mut adapters = self.packages()?;
        adapters.truncate(budget.items.get());
        let selection = channels.context_choice(&self.config);
        let Some(directory) = selection.directory.clone() else {
            return Ok(api::SetupChoices {
                schemas: vec![],
                adapters,
                collector,
                templates: vec![],
            });
        };
        let limit = kyubi_collector::settings::bootstrap()
            .runtime
            .runtime_input_max_bytes;
        let company = self.company_packs(limit)?;
        let catalog = kyubi_context::schema_pack::Catalog::load_with(&directory, &company, limit)
            .map_err(|e| unavailable(&e))?;
        // The packs as cards, built as the simulated front door builds them.
        let schemas = kyubi_schema_choices::choices(
            &directory,
            &company,
            &selection.packs,
            channels
                .edge_id(None)
                .ok()
                .map(|id| id.to_string())
                .as_deref(),
            &selection.defaults,
            limit,
            budget.items.get(),
        )
        .map_err(|e| unavailable(&e))?;
        let mut templates = self.site_templates(
            &directory,
            catalog.selectable().into_iter().collect(),
            limit,
        );
        templates.truncate(budget.items.get());
        Ok(api::SetupChoices {
            schemas,
            adapters,
            collector,
            templates,
        })
    }

    /// Site templates from templates/ beside the schema folder and the site's own beside the
    /// configuration, each checked against the packs and starters this Kyubi has; a template
    /// that fails is left out and logged.
    fn site_templates(
        &self,
        directory: &std::path::Path,
        schemas: std::collections::BTreeSet<String>,
        limit: std::num::NonZeroUsize,
    ) -> Vec<api::TemplateChoice> {
        let card_limits = self.card_limits();
        self.loaded_templates(directory, schemas, limit)
            .into_values()
            .map(|template| api::TemplateChoice {
                card: template.card.and_then(|card| {
                    crate::presentation::checked(card.icon, card.tags, None, card_limits)
                        .map_err(|why| {
                            tracing::warn!(template = %template.id, "its card is not shown: {why}");
                        })
                        .ok()
                }),
                id: template.id,
                label: template.label,
                description: template.description,
                schema: template.schema,
                machine_kinds: template
                    .machine_kinds
                    .into_iter()
                    .map(|k| api::TemplateKind {
                        name: k.name,
                        measures: k.measures,
                    })
                    .collect(),
                sources: template.sources,
                outputs: template.outputs,
                rules: template
                    .rules
                    .into_iter()
                    .map(|r| api::StarterRule {
                        name: r.name,
                        sentence: r.sentence,
                    })
                    .collect(),
                stack: template.stack,
                samples: template.samples,
            })
            .collect()
    }

    /// The site templates this Kyubi offers, checked, by id.
    fn loaded_templates(
        &self,
        directory: &std::path::Path,
        schemas: std::collections::BTreeSet<String>,
        limit: std::num::NonZeroUsize,
    ) -> std::collections::BTreeMap<String, kyubi_context::site_template::SiteTemplate> {
        use kyubi_context::site_template as t;
        let ids = |folder: std::path::PathBuf, kind: &str| -> std::collections::BTreeSet<String> {
            kyubi_context::pack_files::documents(&folder, limit, kind)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(_, text)| {
                    toml::from_str::<toml::Table>(&text)
                        .ok()?
                        .get("id")?
                        .as_str()
                        .map(str::to_owned)
                })
                .collect()
        };
        let starters = kyubi_collector::deploy_folder::packs_folder(None)
            .ok()
            .and_then(|root| std::fs::read_dir(root.join("starters")).ok())
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok()?.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default();
        // The configured folder holds the schema packs; naming, dictionary and templates sit
        // beside it, as in the shipped context/ folder.
        let packs = directory.parent().unwrap_or(directory);
        let known = t::Known {
            schemas,
            naming: ids(packs.join("naming"), "naming"),
            ontologies: ids(packs.join("dictionary"), "dictionary"),
            starters,
        };
        let s = &self.screens;
        let limits = t::Limits {
            folder_bytes: s.template_bytes,
            templates: s.templates,
            items: s.template_items,
            text_chars: s.template_chars,
        };
        let own = super::beside(&self.config, "templates");
        let (templates, left_out) = t::load(&[&packs.join("templates"), &own], &known, limits);
        for (name, why) in left_out {
            tracing::warn!("the site template {name} is not offered: {why}");
        }
        templates
    }

    /// Installed packages that read a source or send to an output, with their declared fields.
    /// A delivery package declares its fields without the read-side setup capability.
    /// The declaration of one field of an installed package, by package id and version.
    pub(crate) fn field_of(
        &self,
        adapter: &str,
        version: &str,
        field: &str,
    ) -> Result<kyubi_adapter_contract::connection_setup::SetupField, api::Error> {
        self.packages()?
            .into_iter()
            .find(|p| p.id == adapter && p.version == version)
            .and_then(|p| p.setup.fields.into_iter().find(|f| f.id == field))
            .ok_or(api::Error::NotFound)
    }

    /// Every field of an installed package, by package id and version.
    pub(crate) fn fields_of(
        &self,
        adapter: &str,
        version: &str,
    ) -> Result<Vec<kyubi_adapter_contract::connection_setup::SetupField>, api::Error> {
        self.packages()?
            .into_iter()
            .find(|p| p.id == adapter && p.version == version)
            .map(|p| p.setup.fields)
            .ok_or(api::Error::NotFound)
    }

    /// A configured connection, as it runs, brought into `draft` to be changed. Its settings
    /// (secret fields keep their store references) and chosen points come with it; what it
    /// reads is offered as found, so a test reads it before anything is browsed again.
    fn opened(
        &self,
        draft: &api::SetupDraft,
        id: &str,
        person: &api::Name,
        now: i64,
    ) -> Result<api::SetupDraft, api::Error> {
        let configured = kyubi_base::connections::exported(&self.config).map_err(|e| {
            tracing::warn!("the configured connections cannot be read: {e:#}");
            api::Error::Unavailable
        })?;
        let running = configured
            .connections
            .into_iter()
            .find(|c| c.id == id)
            .ok_or(api::Error::NotFound)?;
        let direction = if running.resource == kyubi_adapter_contract::adapter::ResourceKind::Sink {
            api::Direction::Out
        } else {
            api::Direction::In
        };
        let connection = api::DraftConnection {
            id: running.id.clone(),
            adapter: running.adapter.clone(),
            version: running.version.clone(),
            values: running.settings.values.clone(),
            secrets: std::collections::BTreeMap::new(),
            points: running.channels.iter().map(|c| c.address.clone()).collect(),
            found: running
                .channels
                .iter()
                .map(|c| api::FoundPoint {
                    channel: c.clone(),
                    name: None,
                    group: None,
                    path: vec![],
                    details: std::collections::BTreeMap::new(),
                })
                .collect(),
            test: None,
            replaces: true,
            certificates: std::collections::BTreeMap::new(),
        };
        draft.opened(direction, connection, person, now)
    }

    fn packages(&self) -> Result<Vec<api::AdapterChoice>, api::Error> {
        use kyubi_adapter_contract::adapter::ResourceKind as R;
        // Chosen packages only: a replaced version's pin is the same package, not another choice.
        let installed = kyubi_collector::adapter_settings::chosen(&self.config).map_err(|e| {
            tracing::warn!("the installed packages cannot be read: {e:#}");
            api::Error::Unavailable
        })?;
        let shown = kyubi_collector::settings::effective(&self.config)
            .map(|policy| self.presentations(policy.packages))
            .unwrap_or_default();
        Ok(installed
            .into_iter()
            .filter_map(|p| {
                let direction = match p.manifest.resources {
                    R::Signals | R::Business => api::Direction::In,
                    R::Sink => api::Direction::Out,
                    R::Names | R::Write | R::Intake | R::Scan => return None,
                };
                Some(api::AdapterChoice {
                    direction,
                    id: p.manifest.id.clone(),
                    version: p.manifest.version.clone(),
                    presentation: shown.get(&p.digest).cloned(),
                    setup: p.manifest.setup.with_essentials(),
                })
            })
            .collect())
    }

    /// The current snapshot plus `connections` from the draft, each through the same step as
    /// `connections template`, with its settings and chosen points. Never stored here.
    fn candidate(
        &self,
        connections: &[&api::DraftConnection],
        browse: bool,
    ) -> anyhow::Result<(
        kyubi_adapter_contract::installed_sources::SourceCandidate,
        String,
    )> {
        let mut candidate = kyubi_base::connections::exported(&self.config)?;
        for connection in connections {
            if connection.replaces {
                // A configured connection being changed: this one takes its place.
                let before = candidate.connections.len();
                candidate.connections.retain(|c| c.id != connection.id);
                anyhow::ensure!(
                    candidate.connections.len() < before,
                    "{} is no longer configured here; remove it from the draft",
                    connection.id
                );
            }
            anyhow::ensure!(
                candidate.connections.iter().all(|c| c.id != connection.id),
                "A connection named {} is already configured here; choose another name",
                connection.id
            );
            kyubi_base::connections::add_connection(
                &self.config,
                &mut candidate,
                &connection.adapter,
                &connection.version,
                &connection.id,
                None,
            )?;
            let added = candidate
                .connections
                .last_mut()
                .ok_or_else(|| anyhow::anyhow!("the connection was not added"))?;
            added.settings.values.extend(connection.values.clone());
            added.channels = connection
                .points
                .iter()
                .filter_map(|p| connection.found.iter().find(|f| &f.channel.address == p))
                .map(|f| f.channel.clone())
                .collect();
            anyhow::ensure!(
                browse
                    || added.resource == kyubi_adapter_contract::adapter::ResourceKind::Sink
                    || !added.channels.is_empty(),
                "Browse and choose the points to read first; a test reads the chosen points"
            );
        }
        let text = toml::to_string_pretty(&candidate)?;
        Ok((candidate, text))
    }

    fn services(
        credentials: std::sync::Arc<dyn kyubi_credentials::CredentialProvider>,
    ) -> impl FnOnce(
        &std::path::Path,
        kyubi_core::EdgeId,
        kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> anyhow::Result<kyubi_base::connections::ProbeServices> {
        move |config, edge, policy| {
            let factory = kyubi_base::package_factory(config, edge, policy, credentials)?;
            Ok(kyubi_base::connections::ProbeServices {
                source: factory.clone(),
                browse: factory.clone(),
                setup: factory,
            })
        }
    }

    /// Apply the signed draft's sources and outputs through the same path as
    /// `connections apply`: test again, review again, store the desired revision. A running
    /// collector then activates it. Ok(Err(cause)) is a refusal in the engine's own words.
    fn apply_signed(&self, draft: &api::SetupDraft, by: &str) -> Result<(), String> {
        let attempt = || -> anyhow::Result<()> {
            let all: Vec<&api::DraftConnection> =
                draft.sources.iter().chain(&draft.outputs).collect();
            let (candidate, text) = self.candidate(&all, false)?;
            let credentials = kyubi_base::secrets::resolver(&self.config);
            let outcome = kyubi_base::connections::apply_candidate(
                &self.config,
                candidate,
                text,
                None,
                false,
                credentials.as_ref(),
                &self.owners,
                &mut |_| true,
                Self::services(credentials.clone()),
                Some(by),
            )?;
            tracing::info!("set-up signed by {by}: {outcome}");
            self.apply_schema(draft, by)?;
            Ok(())
        };
        attempt().map_err(|e| {
            let cause: String = format!("{e:#}").replace(['\r', '\n'], " ");
            cause.chars().take(self.screens.cell_bytes.get()).collect()
        })
    }

    /// Store the schema the signed draft chose, with its template's naming and dictionary packs,
    /// as a reviewed settings revision: Site > Tags offers the schema's levels and the names
    /// are proposed from its packs. A draft that names no schema keeps the configured one.
    pub(super) fn apply_schema(&self, draft: &api::SetupDraft, by: &str) -> anyhow::Result<()> {
        let Some(schema) = draft.schema.as_ref().filter(|s| !s.trim().is_empty()) else {
            return Ok(());
        };
        let channels = kyubi_collector::workspace::load(&self.config)?;
        let (editing, _) = kyubi_collector::workspace::component_edit(&self.config, SCHEMA_OWNER)?;
        let mut next = editing.opening.clone();
        next.values.insert("schema".into(), schema.clone());
        if let Some(directory) = channels.context_choice(&self.config).directory {
            let limit = kyubi_collector::settings::bootstrap()
                .runtime
                .runtime_input_max_bytes;
            let company = self
                .company_packs(limit)
                .map_err(|e| anyhow::anyhow!("the company schema packs cannot be read: {e:?}"))?;
            let schemas =
                kyubi_context::schema_pack::Catalog::load_with(&directory, &company, limit)?
                    .selectable()
                    .into_iter()
                    .collect();
            // What every new tag starts with: the site's name in the field the pack names for it
            // (`site_field`) and the site's one value for each level that is not a column of every
            // tag (the pack's own levels, by its data); other defaults are kept.
            let catalog =
                kyubi_context::schema_pack::Catalog::load_with(&directory, &company, limit)?;
            if let Ok(engine) = catalog.select(&kyubi_context::schema_pack::Selection {
                packs: vec![schema.clone()],
                ..Default::default()
            }) {
                let mut pairs: std::collections::BTreeMap<String, String> = next
                    .values
                    .get("defaults")
                    .map_or("", String::as_str)
                    .split(';')
                    .filter_map(|p| p.split_once('='))
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect();
                let plain = |v: &str| v.trim().replace([';', '='], " ");
                if let Some(name) = draft
                    .site_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    && let Some(field) = engine
                        .pack
                        .card
                        .as_ref()
                        .map(|c| c.site_field.clone())
                        .filter(|f| !f.is_empty())
                {
                    pairs.insert(field, plain(name));
                }
                for level in engine.place_levels().into_iter().filter(|l| !l.per_tag) {
                    match draft.site_levels.get(&level.field).map(|v| plain(v)) {
                        Some(value) if !value.is_empty() => {
                            pairs.insert(level.field, value);
                        }
                        _ => {}
                    }
                }
                next.values.insert(
                    "defaults".into(),
                    pairs
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect::<Vec<_>>()
                        .join(";"),
                );
            }
            let templates = self.loaded_templates(&directory, schemas, limit);
            // The chosen template's packs; with none chosen (only a schema card), the packs every
            // template for that schema starts with, when they agree.
            let starting: Vec<_> = match &draft.template {
                Some(id) => templates.get(id).into_iter().collect(),
                None => templates
                    .values()
                    .filter(|t| t.schema.as_ref() == Some(schema))
                    .collect(),
            };
            for (field, pack) in [
                (
                    "naming",
                    starting.iter().map(|t| &t.naming).collect::<Vec<_>>(),
                ),
                ("dictionary", starting.iter().map(|t| &t.ontology).collect()),
            ] {
                let agreed: std::collections::BTreeSet<_> = pack.into_iter().collect();
                let have = next.values.get(field).is_some_and(|v| !v.is_empty());
                if let [Some(pack)] = agreed.into_iter().collect::<Vec<_>>().as_slice()
                    && (draft.template.is_some() || !have)
                {
                    next.values.insert(field.into(), (*pack).clone());
                }
            }
        }
        if kyubi_collector::workspace::apply_settings(
            &self.config,
            &next,
            kyubi_base::connections::retained_connection_guard,
            Some(by),
        )? {
            tracing::info!("set-up signed by {by}: the site's schema is {schema}");
        }
        Ok(())
    }

    /// Test or browse one draft connection through the same steps as `connections template`,
    /// `review`, `test` and `discover`, on a candidate that is never stored. Ok(Err(cause)) is
    /// the package's or host's own refusal; the found points are bounded by `limit`.
    /// The first field of connection `id` whose value its package's declaration refuses: the
    /// reason in the declaration's words, and the field. None when every value is accepted (or
    /// the package is not installed here, which the attempt itself reports).
    fn field_problem(
        &self,
        draft: &api::SetupDraft,
        id: &str,
    ) -> Result<Option<(String, String)>, api::Error> {
        let connection = draft.connection(id).ok_or(api::Error::NotFound)?;
        let Some(package) = self
            .packages()?
            .into_iter()
            .find(|p| p.id == connection.adapter && p.version == connection.version)
        else {
            return Ok(None);
        };
        Ok(package.setup.fields.iter().find_map(|field| {
            // What the package will be given: the value a person typed (or cleared); a value
            // kept in the secret store; else the field's own default, as the package takes it.
            let value = match connection.values.get(&field.id) {
                Some(value) => value.as_str(),
                None if connection.secrets.contains_key(&field.id) => return None,
                None => field.default.as_deref().unwrap_or(""),
            };
            field
                .validate_value(value)
                .err()
                .map(|reason| (format!("{}: {reason}", field.label), field.id.clone()))
        }))
    }

    fn try_connection(
        &self,
        draft: &api::SetupDraft,
        id: &str,
        browse: bool,
        limit: usize,
        report: &(dyn Fn(u64) + Sync),
    ) -> Result<Result<Tried, String>, api::Error> {
        let connection = draft.connection(id).ok_or(api::Error::NotFound)?;
        let what = if browse { "Browse" } else { "Test" };
        tracing::info!("{what} of source {}: starting the adapter", connection.id);
        report(0);
        let preview = kyubi_base::connections::Preview::new(self.screens.preview_readings);
        let attempt = || -> anyhow::Result<Vec<api::FoundPoint>> {
            let (candidate, text) = self.candidate(&[connection], browse)?;
            let credentials = kyubi_base::secrets::resolver(&self.config);
            let (_, mut launches, _) = kyubi_base::connections::review_candidate(
                &self.config,
                candidate,
                text,
                credentials.as_ref(),
                // The tested connection is checked even when unchanged; another output that
                // cannot start never stops this test.
                Some(connection.id.as_str()),
            )?;
            launches.retain(|l| l.connection.id == connection.id);
            let mut found = Vec::new();
            let mut collect =
                |named: &kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel| {
                    if found.len() < limit {
                        report(found.len() as u64 + 1);
                        found.push(api::FoundPoint {
                            channel: named.channel.clone(),
                            name: Some(named.name.clone()).filter(|n| !n.is_empty()),
                            group: Some(named.path.join(" / ")).filter(|g| !g.is_empty()),
                            path: named.path.clone(),
                            details: named.properties.clone(),
                        });
                    }
                    found.len() < limit
                };
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(kyubi_base::connections::probe(
                &self.config,
                launches,
                false,
                kyubi_base::connections::ProbeContext {
                    credentials: credentials.as_ref(),
                    owners: &self.owners,
                    preview: Some(&preview),
                },
                browse.then_some((connection.id.as_str(), None)),
                &mut collect,
                Self::services(credentials.clone()),
            ))?;
            Ok(found)
        };
        let outcome = attempt();
        // Never silent: the outcome is in the program's log as it is on the screen.
        match &outcome {
            Ok(found) if browse => {
                tracing::info!(
                    "{what} of source {}: {} points found",
                    connection.id,
                    found.len()
                );
            }
            Ok(_) => tracing::info!("{what} of source {}: passed", connection.id),
            Err(error) => tracing::warn!(
                "{what} of source {}: {}",
                connection.id,
                format!("{error:#}").replace(['\r', '\n'], " ")
            ),
        }
        let seen = preview
            .newest()
            .into_iter()
            .map(|s| api::SeenReading {
                address: s.address,
                value: s
                    .value
                    .chars()
                    .take(self.screens.cell_bytes.get())
                    .collect(),
                at_ms: s.at_ms,
            })
            .collect();
        Ok(outcome.map(|found| (found, seen)).map_err(|e| {
            let cause: String = format!("{e:#}").replace(['\r', '\n'], " ");
            cause.chars().take(self.screens.cell_bytes.get()).collect()
        }))
    }

    fn setup_review_now(
        &self,
        caller: &api::Caller,
        change: api::SetupChange,
    ) -> Result<api::ReviewResult, api::Error> {
        let person = caller.person.as_ref().ok_or(api::Error::Unauthorized)?;
        let edit = change.edit.ok_or(api::Error::Unsupported)?;
        if change.resource != api::SetupResource::Draft || change.candidate.id.as_str() != DRAFT {
            return Err(api::Error::NotFound);
        }
        let (view, draft) = self.setup_draft()?;
        if change.candidate.digest != view {
            return Err(api::Error::Conflict);
        }
        if let Some(job) = &change.ask {
            edit.ask_review_step()?;
            self.site_asks
                .get()
                .ok_or(api::Error::NotFound)?
                .check(caller, job, &edit)?;
        }
        // An uploaded pack is checked here as a shipped one is; the edit becomes choosing it, and
        // the pack is kept only when the edit is applied.
        let (edit, upload) = match edit {
            api::SetupEdit::SchemaUpload { text } => {
                let id = self
                    .schema_check(&text)?
                    .id
                    .ok_or(api::Error::Refused(api::Reason::SetupValueInvalid))?;
                (
                    api::SetupEdit::Schema { pack: id.clone() },
                    Some((id, text)),
                )
            }
            other => (other, None),
        };
        // A template must be one offered, with its own schema; a stack only its starters.
        if matches!(
            edit,
            api::SetupEdit::Template { .. } | api::SetupEdit::Stack { .. }
        ) {
            let offered = self
                .setup_choices(api::ReadBudget {
                    calls: std::num::NonZeroUsize::MAX,
                    items: std::num::NonZeroUsize::MAX,
                    bytes: std::num::NonZeroUsize::MAX,
                })?
                .templates;
            let fits = match &edit {
                api::SetupEdit::Template { id, schema } => {
                    offered.iter().any(|t| &t.id == id && &t.schema == schema)
                }
                api::SetupEdit::Stack { starters } => offered
                    .iter()
                    .find(|t| Some(&t.id) == draft.template.as_ref())
                    .is_some_and(|t| starters.iter().all(|s| t.stack.contains(s))),
                _ => true,
            };
            if !fits {
                return Err(api::Error::NotFound);
            }
        }
        // A site level must be one the chosen schema asks the site for.
        if let api::SetupEdit::SiteLevel { level, .. } = &edit
            && !self
                .setup_choices(api::ReadBudget {
                    calls: std::num::NonZeroUsize::MAX,
                    items: std::num::NonZeroUsize::MAX,
                    bytes: std::num::NonZeroUsize::MAX,
                })?
                .schemas
                .iter()
                .filter(|s| Some(&s.id) == draft.schema.as_ref())
                .any(|s| s.site_levels.iter().any(|l| &l.field == level))
        {
            return Err(api::Error::NotFound);
        }
        if let api::SetupEdit::Schema { pack } = &edit
            && upload.is_none()
            && !self
                .setup_choices(api::ReadBudget {
                    calls: std::num::NonZeroUsize::MAX,
                    items: std::num::NonZeroUsize::MAX,
                    bytes: std::num::NonZeroUsize::MAX,
                })?
                .schemas
                .iter()
                .any(|s| &s.id == pack)
        {
            return Err(api::Error::NotFound);
        }
        let now = (self.now)().get();
        // The same checks the store makes; a refused edit is refused here, before any review.
        if let api::SetupEdit::Open { id } = &edit {
            self.opened(&draft, id, person, now)?;
        } else if matches!(
            edit,
            api::SetupEdit::SourceContractLine { .. }
                | api::SetupEdit::SourceContractLines { .. }
                | api::SetupEdit::SourceContractProposal { .. }
        ) {
            self.prepare_source_contract(&edit, person.as_str())?;
        } else if matches!(
            edit,
            api::SetupEdit::ContractLine { .. }
                | api::SetupEdit::ContractLines { .. }
                | api::SetupEdit::ContractProposal { .. }
                | api::SetupEdit::ContractLanguage { .. }
                | api::SetupEdit::ContractTable { .. }
        ) {
            // A contract change is checked against the contract in force when it is applied
            // (a stale one refused); here only that the output has one.
            let output = match &edit {
                api::SetupEdit::ContractLine { output, .. }
                | api::SetupEdit::ContractLines { output, .. }
                | api::SetupEdit::ContractProposal { output }
                | api::SetupEdit::ContractLanguage { output, .. }
                | api::SetupEdit::ContractTable { output, .. } => output,
                _ => unreachable!("matched above"),
            };
            if !self
                .contracts_view()?
                .outputs
                .iter()
                .any(|o| &o.output == output && o.contract.is_some())
            {
                return Err(api::Error::NotFound);
            }
        } else {
            draft.edited(
                &edit,
                person,
                now,
                self.screens.cell_bytes,
                &self.packages()?,
            )?;
        }
        // A secret is refused with its reason when the store cannot keep it; nothing is kept.
        if matches!(edit, api::SetupEdit::Secret { .. }) {
            kyubi_base::secrets::store(&self.config).map_err(|e| {
                tracing::warn!("{e}");
                api::Error::Unavailable
            })?;
        }
        let mut hasher = Sha256::new();
        hasher.update(
            change
                .ask
                .as_ref()
                .map_or(&[][..], |job| job.id.as_str().as_bytes()),
        );
        hasher.update([u8::from(change.ask.is_some())]);
        hasher.update(view.0.as_bytes());
        hasher.update(person.as_str().as_bytes());
        // shape: an edit that cannot be written as JSON.
        hasher.update(serde_json::to_vec(&edit).map_err(|_| api::Error::InvalidRequest)?);
        hasher.update(now.to_be_bytes());
        let key: [u8; 32] = hasher.finalize().into();
        self.pend(
            key,
            caller,
            api::Group::SetUp,
            Work::Setup {
                ask: change.ask,
                base: view,
                edit,
                upload,
            },
        )
    }

    /// Store the edit if the draft is still the one it was reviewed on. A secret goes to the
    /// store before the draft keeps its reference; a test or browse runs outside the draft's
    /// lock and is kept only if nobody changed the draft meanwhile.
    /// Keep an uploaded schema pack for the site, checked again as it is kept.
    fn keep_schema_pack(&self, id: &str, text: &str) -> Result<(), api::Error> {
        if self.schema_check(text)?.id.as_deref() != Some(id) {
            return Err(api::Error::Conflict);
        }
        let folder = kyubi_collector::state::schema_packs_dir(&self.config);
        std::fs::create_dir_all(&folder)
            .and_then(|()| kyubi_fs::save(&folder.join(format!("{id}.toml")), text.as_bytes()))
            .map_err(|e| {
                tracing::warn!("the uploaded schema pack {id} was not kept: {e}");
                api::Error::Unavailable
            })
    }

    fn setup_store(
        &self,
        caller: &api::Caller,
        base: api::Digest,
        edit: &api::SetupEdit,
        from_ask: bool,
        report: &(dyn Fn(u64) + Sync),
    ) -> Result<(), api::Error> {
        let person = caller.person.as_ref().ok_or(api::Error::Unauthorized)?;
        if matches!(
            edit,
            api::SetupEdit::ContractLine { .. }
                | api::SetupEdit::ContractLines { .. }
                | api::SetupEdit::ContractProposal { .. }
                | api::SetupEdit::ContractLanguage { .. }
                | api::SetupEdit::ContractTable { .. }
        ) {
            return self.change_contract(edit, person.as_str());
        }
        if matches!(
            edit,
            api::SetupEdit::SourceContractLine { .. }
                | api::SetupEdit::SourceContractLines { .. }
                | api::SetupEdit::SourceContractProposal { .. }
        ) {
            return self.change_source_contract(edit, person.as_str());
        }
        if matches!(edit, api::SetupEdit::Sign {}) {
            let (view, draft) = self.setup_draft()?;
            if view != base {
                return Err(api::Error::Conflict);
            }
            draft.edited(
                edit,
                person,
                (self.now)().get(),
                self.screens.cell_bytes,
                &[],
            )?;
            // The fit check: an output that can't take the model refuses the sign; one that
            // loses parts signs with the loss recorded in its contract.
            let fits = self.output_fits(&draft);
            let applied = match &fits {
                Err(why) => Err(format!("the outputs' fit cannot be checked: {why}")),
                Ok(fits) => match fits
                    .iter()
                    .find(|f| matches!(f.fit, kyubi_output_mapping::Fit::CantTake(_)))
                {
                    Some(refused) => Err(refused.line()),
                    None => self.apply_signed(&draft, person.as_str()),
                },
            };
            let applied = match (applied, &fits) {
                (Ok(()), Ok(fits)) => self.keep_contracts(fits, person.as_str()),
                (other, _) => other,
            };
            // The signed sources' points go to Site > Tags to be named (never silently skipped).
            if applied.is_ok()
                && let Err(e) = self.name_candidates(person.as_str())
            {
                tracing::warn!(
                    "set-up signed, but the points to name were not added yet (tried again): {e:#}"
                );
                if let Ok(mut pending) = self.naming_pending.lock() {
                    *pending = Some(person.as_str().to_owned());
                }
            }
            let _one = self
                .setup_draft
                .lock()
                .map_err(|_| api::Error::Unavailable)?;
            let (now_view, now_draft) = self.setup_draft()?;
            if now_view != base {
                return Err(api::Error::Conflict);
            }
            let next = now_draft.signing(api::DraftSign {
                by: person.as_str().to_owned(),
                at_ms: (self.now)().get(),
                ok: applied.is_ok(),
                cause: applied.err(),
            });
            let bytes = serde_json::to_vec_pretty(&next).map_err(|_| api::Error::Unavailable)?;
            return kyubi_collector::at_rest::seal_file(DRAFT_FILE, &bytes)
                .map_err(anyhow::Error::from)
                .and_then(|sealed| kyubi_collector::files::save(&self.setup_path(), &sealed))
                .map_err(|e| {
                    tracing::warn!("the set-up draft was not stored: {e:#}");
                    api::Error::Unavailable
                });
        }
        let worked = match edit {
            api::SetupEdit::Test { id } | api::SetupEdit::Browse { id } => {
                let (view, draft) = self.setup_draft()?;
                if view != base {
                    return Err(api::Error::Conflict);
                }
                let browse = matches!(edit, api::SetupEdit::Browse { .. });
                let settings = sha(&serde_json::to_vec(&draft.connection(id))
                    .map_err(|_| api::Error::Unavailable)?);
                // A value the package's own declaration refuses is named at its field, and the
                // package is not started for it.
                let (outcome, field) = match self.field_problem(&draft, id)? {
                    Some((cause, field)) => (Err(cause), Some(field)),
                    None => (
                        self.try_connection(
                            &draft,
                            id,
                            browse,
                            self.screens.page_items.get(),
                            report,
                        )?,
                        None,
                    ),
                };
                Some((id, browse, settings, outcome, field))
            }
            _ => None,
        };
        let _one = self
            .setup_draft
            .lock()
            .map_err(|_| api::Error::Unavailable)?;
        let (view, draft) = self.setup_draft()?;
        if view != base {
            return Err(api::Error::Conflict);
        }
        let now = (self.now)().get();
        if let api::SetupEdit::Open { id } = edit {
            let next = self.opened(&draft, id, person, now)?;
            return self.keep_draft(&next);
        }
        let next = match worked {
            Some((id, true, _, Ok((found, _)), _)) => draft.browsed(id, found)?,
            Some((id, browse, settings, outcome, field)) => {
                let cause = outcome.as_ref().err().cloned();
                let preview = outcome.map(|(_, seen)| seen).unwrap_or_default();
                draft.tested(
                    id,
                    api::DraftTest {
                        at_ms: now,
                        ok: cause.is_none() && !browse,
                        cause,
                        field,
                        settings,
                        preview,
                    },
                )?
            }
            None => {
                let mut next = draft.edited(
                    edit,
                    person,
                    now,
                    self.screens.cell_bytes,
                    &self.packages()?,
                )?;
                if from_ask {
                    next.mark_ask_edit(edit, &draft)?;
                }
                let store = || {
                    kyubi_base::secrets::store(&self.config).map_err(|e| {
                        tracing::warn!("{e}");
                        api::Error::Unavailable
                    })
                };
                match edit {
                    api::SetupEdit::Secret { id, field, value } => {
                        let reference = api::secret_reference(id, field);
                        let name = reference.split_once(':').map_or("", |(_, n)| n);
                        match value {
                            Some(text) => store()?.put(name, &text.0),
                            None => store()?.remove(name),
                        }
                        .map_err(|e| {
                            tracing::warn!("{e}");
                            api::Error::Unavailable
                        })?;
                        tracing::info!("secret {field} of {id} changed by {}", person.as_str());
                    }
                    api::SetupEdit::Remove { id } => {
                        if let Some(gone) = draft.connection(id) {
                            for field in gone.secrets.keys() {
                                let reference = api::secret_reference(id, field);
                                let name = reference.split_once(':').map_or("", |(_, n)| n);
                                store()?.remove(name).map_err(|_| api::Error::Unavailable)?;
                            }
                        }
                    }
                    api::SetupEdit::Certificate {
                        id,
                        field,
                        pem,
                        name,
                    } => {
                        return self.keep_certificate(
                            &next,
                            (id, field),
                            &pem.0,
                            name.as_deref(),
                            person.as_str(),
                            now,
                        );
                    }
                    _ => {}
                }
                next
            }
        };
        self.keep_draft(&next)
    }

    /// Keep an uploaded certificate or key where the service reads it (its own state folder; a
    /// key private), then the draft that names it and says what it certifies.
    fn keep_certificate(
        &self,
        next: &api::SetupDraft,
        (id, field): (&str, &str),
        pem: &str,
        name: Option<&str>,
        by: &str,
        now: i64,
    ) -> Result<(), api::Error> {
        let read = kyubi_security::pem_file::read(pem).map_err(|why| {
            tracing::info!("certificate for {field} of {id} refused: {why}");
            api::Error::Refused(api::Reason::SetupValueInvalid)
        })?;
        let folder = kyubi_collector::state::dir(&self.config).join("certificates");
        let path = folder.join(api::certificate_file(id, field));
        let kept = std::fs::create_dir_all(&folder).and_then(|()| match read {
            kyubi_security::pem_file::PemFile::Key => kyubi_fs::save_private(&path, pem.as_bytes()),
            kyubi_security::pem_file::PemFile::Certificate { .. } => {
                kyubi_fs::save(&path, pem.as_bytes())
            }
        });
        kept.map_err(|e| {
            tracing::warn!("the certificate for {field} of {id} was not kept: {e}");
            api::Error::Unavailable
        })?;
        let (subject, not_after_ms) = match read {
            kyubi_security::pem_file::PemFile::Certificate {
                subject,
                not_after_ms,
            } => (subject, Some(not_after_ms)),
            kyubi_security::pem_file::PemFile::Key => (String::new(), None),
        };
        tracing::info!("certificate for {field} of {id} uploaded by {by}");
        let certified = next.certified(
            id,
            field,
            &path.to_string_lossy(),
            api::DraftCertificate {
                subject,
                not_after_ms,
                by: by.to_owned(),
                at_ms: now,
                name: name.map(str::to_owned),
            },
        )?;
        self.keep_draft(&certified)
    }

    /// Store the draft at rest (encrypted when the site encrypts).
    fn keep_draft(&self, next: &api::SetupDraft) -> Result<(), api::Error> {
        let bytes = serde_json::to_vec_pretty(next).map_err(|_| api::Error::Unavailable)?;
        kyubi_collector::at_rest::seal_file(DRAFT_FILE, &bytes)
            .map_err(anyhow::Error::from)
            .and_then(|sealed| kyubi_collector::files::save(&self.setup_path(), &sealed))
            .map_err(|e| {
                tracing::warn!("the set-up draft was not stored: {e:#}");
                api::Error::Unavailable
            })
    }
}

#[async_trait]
impl api::SetUp for Ports {
    async fn inspect(
        &self,
        _caller: &api::Caller,
        _resource: api::SetupResource,
        _budget: api::ReadBudget,
    ) -> Result<api::Page<api::Artifact>, api::Error> {
        Err(api::Error::Unsupported)
    }

    async fn review(
        &self,
        caller: &api::Caller,
        change: api::SetupChange,
    ) -> Result<api::ReviewResult, api::Error> {
        let me = self.me.upgrade().ok_or(api::Error::Unavailable)?;
        let caller = caller.clone();
        tokio::task::spawn_blocking(move || me.setup_review_now(&caller, change))
            .await
            .map_err(|_| api::Error::Unavailable)?
    }

    async fn apply(
        &self,
        caller: &api::Caller,
        reviewed: api::Apply,
    ) -> Result<api::JobHandle, api::Error> {
        let pending = self.take(caller, &reviewed, api::Group::SetUp)?;
        let Work::Setup {
            base,
            edit,
            upload,
            ask,
        } = pending.work
        else {
            return Err(api::Error::UnknownReview);
        };
        let owner = caller.clone();
        self.submit_reporting(caller, api::Group::SetUp, move |me, report| {
            if let Some((id, text)) = &upload {
                me.keep_schema_pack(id, text)?;
            }
            // The Ask job's proposal is taken once, before the draft is written; given back
            // when the write fails.
            let from_ask = ask.is_some();
            if let Some(job) = &ask {
                me.site_asks
                    .get()
                    .ok_or(api::Error::NotFound)?
                    .spend(&owner, job, &edit)?;
            }
            let stored = me.setup_store(&owner, base, &edit, from_ask, report);
            if let (Err(_), Some(job), Some(asks)) = (&stored, &ask, me.site_asks.get()) {
                asks.release(job, &edit);
            }
            stored
        })
        .await
    }
}
