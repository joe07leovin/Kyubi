//! Owner-bound settings transactions over the installed package Setup port.
//! Protocol fields, local identity effects and validation belong to the package.
use super::*;
use anyhow::Context as _;
use kyubi_adapter_contract::adapter_capabilities::{SetupContext, SetupFactory, SourceDefinition};
use kyubi_adapter_contract::connection_setup::{
    SetupAdapter, SetupDraft, SetupReport, SetupReview,
};

#[path = "workspace_package_new.rs"]
mod create;
pub(super) use create::adapters as new_adapters;
pub(super) use create::prefill;

#[derive(Clone)]
pub(super) enum Target {
    Connection,
    New(SetupAdapter),
    Channel(SignalKey),
}
#[derive(Clone)]
pub(super) struct Edit {
    pub schema: SetupAdapter,
    pub opening: SetupDraft,
    pub tested: Option<SetupDraft>,
    pub pending: Option<SetupDraft>,
    definition: SourceDefinition,
    target: Target,
    base: String,
    store: PathBuf,
    policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    actor: String,
}
impl Edit {
    pub fn open(
        config: &Path,
        id: &DeviceId,
        target: Target,
        by: Option<&str>,
        expected_policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> anyhow::Result<Self> {
        let store = kyubi_collector::state::store(config);
        let _lock = kyubi_collector::files::lock_destination(&store)?;
        mapping_commit::verify_active(&store)?;
        let policy = kyubi_collector::settings::effective(config)?;
        anyhow::ensure!(
            policy == expected_policy,
            "Workspace policy changed; reopen settings"
        );
        let collection = capture(config, &store)?;
        let channels = validate_collection(config, &serde_json::to_vec(&collection)?)?;
        let definition = channels
            .installed
            .definitions(policy.security)
            .map_err(anyhow::Error::msg)?
            .into_iter()
            .find(|definition| definition.connection.id == id.as_str())
            .ok_or_else(|| anyhow!("Installed connection settings are unavailable"))?;
        definition
            .connection
            .validate(policy.admission)
            .map_err(anyhow::Error::msg)?;
        let package = kyubi_config::installed_sources::resolve_instance(
            &kyubi_collector::state::dir(config),
            &definition.instance(),
            policy.packages,
            policy.packages.executable_bytes,
        )
        .map_err(anyhow::Error::msg)?
        .package;
        anyhow::ensure!(
            package
                .manifest
                .capabilities
                .contains(&kyubi_adapter_contract::adapter::ReadCapability::Setup),
            "Package does not declare Setup"
        );
        let (schema, opening) = match &target {
            Target::New(_) => anyhow::bail!("Use new package setup"),
            Target::Connection => (
                package.manifest.setup.clone(),
                definition.connection.settings.clone(),
            ),
            Target::Channel(key) => {
                anyhow::ensure!(&key.device == id, "Channel belongs to another connection");
                let wire = collection
                    .source_catalog
                    .get(id.as_str())
                    .and_then(|entries| {
                        entries
                            .iter()
                            .find(|wire| wire.address == key.address.as_str())
                    })
                    .ok_or_else(|| {
                        anyhow!("Save/apply the channel catalogue before editing read options")
                    })?;
                let schema = package
                    .manifest
                    .channel_setup
                    .clone()
                    .ok_or_else(|| anyhow!("Package does not declare per-channel settings"))?;
                let draft = SetupDraft {
                    adapter: schema.id.clone(),
                    values: wire.settings.clone(),
                };
                (schema, draft)
            }
        };
        schema
            .validate_draft_details(&opening)
            .map_err(anyhow::Error::msg)?;
        Ok(Self {
            schema,
            opening,
            definition,
            target,
            base: collection_head(config, &store)?,
            store,
            policy,
            actor: kyubi_collector::mapping_history::who(by)?.to_string(),
            pending: None,
            tested: None,
        })
    }
    fn current(&self, config: &Path) -> anyhow::Result<()> {
        anyhow::ensure!(
            kyubi_collector::state::store(config) == self.store
                && kyubi_collector::settings::effective(config)? == self.policy,
            "Workspace location or policy changed; reopen settings"
        );
        mapping_commit::verify_active(&self.store)?;
        anyhow::ensure!(
            mapping_bundle::read_marker(&self.store)?.is_none()
                && collection_head(config, &self.store)? == self.base,
            "Workspace revision changed; reopen settings"
        );
        Ok(())
    }
    pub fn candidate(
        &self,
        config: &Path,
        draft: &SetupDraft,
    ) -> anyhow::Result<AdditionalConnection> {
        let _lock = kyubi_collector::files::lock_destination(&self.store)?;
        self.current(config)?;
        self.schema
            .validate_draft_details(draft)
            .map_err(anyhow::Error::msg)?;
        let retained = retained_connection_guard(config, &self.store)?;
        let mut collection = capture(config, &self.store)?;
        match &self.target {
            Target::New(_) => {
                let mut source = self.definition.connection.clone();
                source.settings = self.package_draft(draft)?;
                let mut installed = collection
                    .installed
                    .clone()
                    .ok_or_else(|| anyhow!("Missing source configuration"))?;
                anyhow::ensure!(
                    !installed.connections.iter().any(|old| old.id == source.id),
                    "Connection ID already configured"
                );
                installed.connections.push(source);
                collection.replace_package_sources(installed);
            }
            Target::Connection => {
                let mut sources = collection
                    .installed
                    .clone()
                    .ok_or_else(|| anyhow!("Missing package sources"))?;
                let source = sources
                    .connections
                    .iter_mut()
                    .find(|source| source.id == self.definition.connection.id)
                    .ok_or_else(|| anyhow!("Connection owner is unavailable"))?;
                source.settings = self.package_draft(draft)?;
                collection.replace_package_sources(sources);
            }
            Target::Channel(key) => {
                let wire = collection
                    .source_catalog
                    .get_mut(key.device.as_str())
                    .and_then(|entries| {
                        entries
                            .iter_mut()
                            .find(|wire| wire.address == key.address.as_str())
                    })
                    .ok_or_else(|| anyhow!("Channel owner is unavailable"))?;
                wire.settings = draft.values.clone();
                let sources = collection
                    .installed
                    .as_mut()
                    .ok_or_else(|| anyhow!("Missing package sources"))?;
                let source = sources
                    .connections
                    .iter_mut()
                    .find(|source| source.id == key.device.as_str())
                    .ok_or_else(|| anyhow!("Connection owner is unavailable"))?;
                for selected in &mut source.channels {
                    if selected.address == key.address.as_str() {
                        selected.settings = draft.values.clone();
                    }
                }
            }
        }
        let active = validate_collection(config, &serde_json::to_vec(&collection)?)?;
        admit_packages(config, &active, &collection)?;
        let fields: Vec<_> = self
            .schema
            .fields
            .iter()
            .filter(|field| self.opening.values.get(&field.id) != draft.values.get(&field.id))
            .map(|field| field.label.as_str())
            .collect();
        let mut candidate = connection_change(
            config,
            &self.store,
            collection,
            retained,
            format!(
                "Package settings for {}. Changed fields: {}. {}",
                self.definition.connection.id,
                fields.join(", "),
                kyubi_adapter_contract::connection_setup::SettingsActivation::ReviewedWorkerReplacement
                    .notice()
            ),
        )?;
        candidate.evidence_name = "package-settings.toml";
        Ok(candidate)
    }
    fn context(&self, draft: &SetupDraft) -> anyhow::Result<SetupContext> {
        Ok(SetupContext {
            connection: self.definition.connection.id.clone(),
            actor: self.actor.clone(),
            configuration: mapping_commit::digest_of(&serde_json::to_vec(&(
                &self.base,
                &self.definition,
                draft,
                self.policy,
            ))?),
            now_ms: kyubi_collector::log_view::now().get(),
        })
    }
    pub fn report(&self) -> SetupReport {
        let mut details = vec![
            (
                "Connection (fixed)".into(),
                self.definition.connection.id.clone(),
            ),
            (
                "Package pin (fixed)".into(),
                format!(
                    "{} {} {}",
                    self.definition.connection.adapter,
                    self.definition.connection.version,
                    self.definition.connection.digest
                ),
            ),
            (
                "Activation".into(),
                kyubi_adapter_contract::connection_setup::SettingsActivation::ReviewedWorkerReplacement
                    .notice()
                    .into(),
            ),
        ];
        if let Target::Channel(key) = &self.target {
            details.push(("Channel (fixed)".into(), key.address.to_string()));
        }
        SetupReport {
            summary: "Edit declared package settings; collection choices stay unchanged".into(),
            details,
        }
    }
    pub fn display_schema(&self) -> SetupAdapter {
        let mut schema = self.schema.clone();
        schema.label = format!("{} / {}", self.definition.connection.id, schema.label);
        schema
    }
    pub async fn test(
        &self,
        config: &Path,
        draft: SetupDraft,
        factory: &dyn SetupFactory,
    ) -> anyhow::Result<SetupReport> {
        self.candidate(config, &draft)?;
        let mut session = factory.setup(&self.definition.instance()).await?;
        let result = async {
            self.matches(session.as_ref())?;
            Ok::<_, anyhow::Error>(session.validate(self.package_draft(&draft)?).await?)
        }
        .await;
        let closed = session.close().await;
        let report = result?;
        closed?;
        self.candidate(config, &draft)?;
        Ok(report)
    }
    fn matches(
        &self,
        session: &dyn kyubi_adapter_contract::adapter_capabilities::Setup,
    ) -> anyhow::Result<()> {
        let schema = match self.target {
            Target::Connection | Target::New(_) => Some(session.declaration()),
            Target::Channel(_) => session.channel_declaration(),
        }
        .ok_or_else(|| anyhow!("Package no longer offers this settings capability"))?;
        anyhow::ensure!(
            serde_json::to_vec(schema)?
                == serde_json::to_vec(match &self.target {
                    Target::New(declaration) => declaration,
                    _ => &self.schema,
                })?,
            "Package declaration changed; reopen settings"
        );
        Ok(())
    }
    pub async fn preparation(
        &self,
        config: &Path,
        draft: SetupDraft,
        action: String,
        confirm: Option<String>,
        factory: &dyn SetupFactory,
    ) -> anyhow::Result<SetupReview> {
        self.schema
            .validate_draft_details(&draft)
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            self.schema.actions.iter().any(|item| item.id == action),
            "Preparation action is not declared for this owner"
        );
        let _lock = kyubi_collector::files::lock_destination(&self.store)?;
        self.current(config)?;
        let context = self.context(&draft)?;
        let mut session = factory.setup(&self.definition.instance()).await?;
        let result = async {
            self.matches(session.as_ref())?;
            let reviewed = session.review(self.package_draft(&draft)?, action.clone(), context.clone()).await?;
            let digest = mapping_commit::digest_of(&serde_json::to_vec(&(&context.configuration, &context.actor, &action, &reviewed.digest))?);
            if let Some(expected) = confirm {
                anyhow::ensure!(expected == digest, "Preparation evidence or proposal changed; review again");
                let report = session.confirm(self.package_draft(&draft)?, action, context, reviewed.digest).await
                    .context("Local preparation may have completed; inspect package receipts and public material before retrying")?;
                Ok::<_, anyhow::Error>(SetupReview { digest, report })
            } else { Ok(SetupReview { digest, report: reviewed.report }) }
        }.await;
        let closed = session.close().await;
        let result = result?;
        closed.context(
            "Preparation session close failed; inspect local receipts/material before any retry",
        )?;
        Ok(result)
    }
}
