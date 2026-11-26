//! Host identity/runtime fields around a verified package-owned declaration.
use super::*;
use kyubi_adapter_contract::adapter::{EntryPoint, InstalledAdapter, PackageRepository as _};
use kyubi_adapter_contract::connection_setup::{SetupField, SetupOption, SetupValueKind};
use kyubi_adapter_contract::installed_sources::{InstalledConnection, SourcePolicy};

const ID: &str = "connection_id";
const RUNTIME: &str = "runtime_profile";
const PREFIX: &str = "setting_";

pub(crate) fn adapters(config: &Path) -> anyhow::Result<Vec<SetupAdapter>> {
    let policy = kyubi_collector::settings::effective(config)?;
    let repository = kyubi_config::packages::DirectoryPackages::in_state(
        &kyubi_collector::state::dir(config),
        policy.packages,
    )
    .map_err(anyhow::Error::msg)?;
    repository
        .installed()
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .filter(|package| {
            package
                .manifest
                .capabilities
                .contains(&kyubi_adapter_contract::adapter::ReadCapability::Setup)
        })
        .map(|package| form(config, &package))
        .collect()
}
fn form(config: &Path, package: &InstalledAdapter) -> anyhow::Result<SetupAdapter> {
    let limit = kyubi_collector::settings::effective(config)?
        .runtime
        .runtime_input_max_bytes;
    let mut schema = package.manifest.setup.clone();
    schema.id = format!("installed-{}", package.digest);
    schema.label = format!("{} / {}", schema.label, package.manifest.version);
    schema.description = format!(
        "{}\nPackage {} / {} / {}. Test executes this reviewed local package; saving does not enable collection.",
        schema.description, package.manifest.id, package.manifest.version, package.digest
    );
    let reserved = schema
        .fields
        .iter()
        .try_fold(0_usize, |total, field| {
            total.checked_add(field.max_bytes.get())
        })
        .ok_or_else(|| anyhow!("Setup field budget overflow"))?;
    let hosts = 1 + usize::from(matches!(package.manifest.entry, EntryPoint::Runtime { .. }));
    let limit = std::num::NonZeroUsize::new(limit.get().saturating_sub(reserved) / hosts)
        .ok_or_else(|| anyhow!("Setup declaration leaves no host-field input budget"))?;
    for field in &mut schema.fields {
        field.id = format!("{PREFIX}{}", field.id);
    }
    for part in &mut schema.device_identity {
        part.field = format!("{PREFIX}{}", part.field);
    }
    schema.fields.insert(
        0,
        SetupField {
            essential: None,
            draft: None,
            id: ID.into(),
            label: "Connection ID".into(),
            help: "Unique immutable source identity, separate from adapter settings".into(),
            required: true,
            max_bytes: limit,
            kind: SetupValueKind::Text,
            default: None,
            apply: None,
        },
    );
    if matches!(package.manifest.entry, EntryPoint::Runtime { .. }) {
        let profiles = load_for_edit(config)?.installed.runtimes;
        let options: Vec<_> = profiles
            .into_iter()
            .map(|profile| SetupOption {
                label: profile.id.clone(),
                value: profile.id,
            })
            .collect();

        schema.fields.insert(
            1,
            SetupField {
                essential: None,
                draft: None,
                id: RUNTIME.into(),
                label: "Reviewed runtime profile".into(),
                help: "Pinned executable and invocation; test runs this local code".into(),
                required: true,
                max_bytes: limit,
                default: options.first().map(|option| option.value.clone()),
                kind: if options.is_empty() {
                    SetupValueKind::Text
                } else {
                    SetupValueKind::Choice { options }
                },
                apply: None,
            },
        );
    }
    schema.validate().map_err(anyhow::Error::msg)?;
    Ok(schema)
}

pub(crate) fn prefill(
    config: &Path,
    package: &InstalledAdapter,
    draft: SetupDraft,
) -> anyhow::Result<SetupDraft> {
    let mut candidate = form(config, package)?
        .initial_draft()
        .map_err(anyhow::Error::msg)?;
    for (key, value) in draft.values {
        candidate.values.insert(format!("{PREFIX}{key}"), value);
    }
    Ok(candidate)
}
impl Edit {
    pub fn open_new(
        config: &Path,
        draft: &SetupDraft,
        by: Option<&str>,
        expected_policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> anyhow::Result<Self> {
        let store = kyubi_collector::state::store(config);
        let _lock = kyubi_collector::files::lock_destination(&store)?;
        let policy = kyubi_collector::settings::effective(config)?;
        anyhow::ensure!(policy == expected_policy, "Policy changed; reopen setup");
        mapping_commit::verify_active(&store)?;
        let repository = kyubi_config::packages::DirectoryPackages::in_state(
            &kyubi_collector::state::dir(config),
            policy.packages,
        )
        .map_err(anyhow::Error::msg)?;
        let package = repository
            .installed()
            .map_err(anyhow::Error::msg)?
            .into_iter()
            .find(|package| format!("installed-{}", package.digest) == draft.adapter)
            .ok_or_else(|| anyhow!("Exact setup package is no longer installed"))?;
        let schema = form(config, &package)?;
        schema
            .validate_draft_details(draft)
            .map_err(anyhow::Error::msg)?;
        let id = draft
            .values
            .get(ID)
            .ok_or_else(|| anyhow!("Connection ID is required"))?;
        DeviceId::new(id)?;
        let collection = capture(config, &store)?;
        let installed = collection
            .installed
            .as_ref()
            .ok_or_else(|| anyhow!("Missing source configuration"))?;
        anyhow::ensure!(
            !installed.connections.iter().any(|source| &source.id == id),
            "Connection ID already configured"
        );
        let runtime = draft.values.get(RUNTIME).cloned();
        let runtime_profile = runtime
            .as_ref()
            .map(|id| {
                installed
                    .runtimes
                    .iter()
                    .find(|profile| &profile.id == id)
                    .cloned()
                    .ok_or_else(|| anyhow!("Reviewed runtime is unavailable"))
            })
            .transpose()?;
        let source_policy: SourcePolicy =
            kyubi_config::input::parse_toml(kyubi_config::installed_sources::DEFAULTS)?;
        let definition = SourceDefinition {
            connection: InstalledConnection {
                resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
                id: id.clone(),
                adapter: package.manifest.id.clone(),
                version: package.manifest.version.clone(),
                digest: package.digest.clone(),
                runtime,
                enabled: true,
                settings: SetupDraft {
                    adapter: package.manifest.id.clone(),
                    values: draft
                        .values
                        .iter()
                        .filter_map(|(key, value)| {
                            key.strip_prefix(PREFIX)
                                .map(|key| (key.to_owned(), value.clone()))
                        })
                        .collect(),
                },
                channels: Vec::new(),
                policy: source_policy,
            },
            runtime_profile,
            security: policy.security,
        };
        kyubi_config::installed_sources::resolve_instance(
            &kyubi_collector::state::dir(config),
            &definition.instance(),
            policy.packages,
            policy.packages.executable_bytes,
        )
        .map_err(anyhow::Error::msg)?;
        let base = collection_head(config, &store)?;
        let opening = schema.initial_draft().map_err(anyhow::Error::msg)?;
        Ok(Self {
            schema,
            opening,
            tested: None,
            pending: None,
            definition,
            target: Target::New(package.manifest.setup),
            base,
            store,
            policy,
            actor: kyubi_collector::mapping_history::who(by)?.to_string(),
        })
    }
    pub fn is_new(&self) -> bool {
        matches!(self.target, Target::New(_))
    }
    pub fn package_draft(&self, draft: &SetupDraft) -> anyhow::Result<SetupDraft> {
        if let Target::New(schema) = &self.target {
            anyhow::ensure!(
                draft.values.get(ID) == Some(&self.definition.connection.id)
                    && draft.values.get(RUNTIME) == self.definition.connection.runtime.as_ref(),
                "Connection identity or runtime changed; test again"
            );
            Ok(SetupDraft {
                adapter: schema.id.clone(),
                values: draft
                    .values
                    .iter()
                    .filter_map(|(key, value)| {
                        key.strip_prefix(PREFIX)
                            .map(|key| (key.to_owned(), value.clone()))
                    })
                    .collect(),
            })
        } else {
            Ok(draft.clone())
        }
    }
}
