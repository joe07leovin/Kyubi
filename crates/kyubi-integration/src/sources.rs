//! Protocol-neutral source-configuration planning. No store, process or driver dependency.
use kyubi_adapter_contract::{
    adapter::{InstalledAdapter, ReadCapability, ResourceKind},
    configuration::AdmissionPolicy,
    installed_sources::{InstalledSources, SourceCandidate},
};
use kyubi_core::Hash32;
use sha2::{Digest, Sha256};

/// Exact proposed installed-source snapshot and revision-bound confirmation.
pub struct Review {
    /// Collection head the operator reviewed; retained through the final store CAS.
    pub expected: String,
    /// Immutable stored source section with exact original text.
    pub desired: InstalledSources,
    /// Confirmation digest binding desired data and the opening collection head.
    pub digest: String,
}

/// Installed execution ownership binds exact settings, selection and selected runtime.
/// The ingress domain is external; each raw channel retains its own wire protocol code.
pub fn origin(
    connection: &kyubi_adapter_contract::installed_sources::InstalledConnection,
    runtime: Option<&kyubi_adapter_contract::installed_sources::RuntimeProfile>,
) -> Result<Hash32, String> {
    let bytes = serde_json::to_vec(&(connection, runtime))
        .map_err(|_| "Cannot encode installed source ownership")?;
    let configuration = Hash32::from_bytes(Sha256::digest(bytes).into());
    let package = connection
        .digest
        .parse::<Hash32>()
        .map_err(|_| "Invalid installed package pin")?;
    Ok(kyubi_adapter_contract::adapter_source::installed_origin(
        &connection.adapter,
        &connection.id,
        package,
        configuration,
    ))
}

/// Validate the package capabilities and settings of the part of the desired revision that
/// `checked` picks (the caller's rule: connections an unchanged, separately held one never
/// refuses); the review's digest still covers the whole revision. No successful connection
/// is implied.
pub fn review(
    candidate: &SourceCandidate,
    submitted: &str,
    current: &str,
    packages: &[InstalledAdapter],
    admission: AdmissionPolicy,
    checked: &dyn Fn(&InstalledSources) -> InstalledSources,
) -> Result<Review, String> {
    if candidate.version != 1 || candidate.expected != current {
        return Err(
            "Unsupported or stale source candidate; export the current revision and review again"
                .into(),
        );
    }
    let desired = candidate.sources(submitted.to_owned());
    validate(&checked(&desired), packages, admission)?;
    let bytes = serde_json::to_vec(&(candidate.version, &candidate.expected, &desired))
        .map_err(|_| "Cannot encode source review")?;
    let mut hash = Sha256::new();
    hash.update(b"kyubi/source-configuration-review/v1\0");
    hash.update(bytes);
    Ok(Review {
        expected: candidate.expected.clone(),
        desired,
        digest: Hash32::from_bytes(hash.finalize().into()).to_string(),
    })
}

/// Recheck the same eligibility contract at collector startup, without execution or mutation.
pub fn validate(
    desired: &InstalledSources,
    packages: &[InstalledAdapter],
    admission: AdmissionPolicy,
) -> Result<(), String> {
    desired
        .validate(admission)
        .map_err(|error| error.to_string())?;
    for connection in &desired.connections {
        let package = packages
            .iter()
            .find(|p| {
                p.manifest.id == connection.adapter
                    && p.manifest.version == connection.version
                    && p.digest == connection.digest
            })
            .ok_or("Pinned adapter package is not installed")?;
        package
            .manifest
            .validate_credentials()
            .map_err(|error| error.to_string())?;
        if connection.enabled
            && connection.resource == ResourceKind::Signals
            && !connection.channels.is_empty()
        {
            kyubi_adapter_contract::device_identity::address(
                &package.manifest.setup,
                &connection.settings,
                connection.policy.device_address.as_deref(),
            )
            .map_err(|cause| format!("Source {}: {cause}", connection.id))?;
        }
        if package.manifest.resources != connection.resource {
            return Err("Connection resource does not match its pinned package".into());
        }
        if connection.resource == ResourceKind::Business {
            if package.manifest.contract != "business-v1"
                || !package
                    .manifest
                    .capabilities
                    .contains(&ReadCapability::BusinessPages)
                || !connection.channels.is_empty()
            {
                return Err("Business connections require the business page contract, not selected signal channels".into());
            }
            package
                .manifest
                .setup
                .validate_draft_details(&connection.settings)
                .map_err(|error| error.to_string())?;
            continue;
        }
        if connection.resource == ResourceKind::Names {
            if package.manifest.contract != "source-v3"
                || package.manifest.capabilities != [ReadCapability::Browse]
                || !connection.channels.is_empty()
            {
                return Err(
                    "Names readers only browse supplied documents; collection is not allowed"
                        .into(),
                );
            }
            package
                .manifest
                .setup
                .validate_draft_details(&connection.settings)
                .map_err(|error| error.to_string())?;
            continue;
        }
        if connection.resource == ResourceKind::Sink {
            if package.manifest.contract != kyubi_adapter_contract::adapter_sink::CONTRACT
                || !connection.channels.is_empty()
            {
                return Err(
                    "Delivery connections require sealed evidence, not selected source channels"
                        .into(),
                );
            }
            let sink = package
                .manifest
                .sink
                .as_ref()
                .ok_or("Package delivery declaration missing")?;
            sink.validate().map_err(str::to_owned)?;
            package
                .manifest
                .setup
                .validate_draft_details(&connection.settings)
                .map_err(|error| error.to_string())?;
            continue;
        }
        if !matches!(
            package.manifest.contract.as_str(),
            "source-v3" | "source-v4"
        ) || package.manifest.resources != ResourceKind::Signals
            || !package
                .manifest
                .capabilities
                .contains(&ReadCapability::Read)
        {
            return Err("Adapter does not support the read-only signal source contract".into());
        }
        package
            .manifest
            .setup
            .validate_draft_details(&connection.settings)
            .map_err(|error| error.to_string())?;
        validate_catalog_channels(package, &connection.channels)?;
        if (!package.manifest.setup.actions.is_empty()
            && !package
                .manifest
                .capabilities
                .contains(&ReadCapability::Setup))
            || package.manifest.setup.fields.iter().any(|field| {
                package.manifest.contract == "source-v3"
                    && matches!(
                        field.kind,
                        kyubi_adapter_contract::connection_setup::SetupValueKind::Reference
                    )
            })
        {
            return Err("Source preparation needs the declared setup capability; credential references need a source-v4 package. Do not substitute inline secrets".into());
        }
        for requirement in &package.manifest.credentials {
            if requirement.value_max_bytes > connection.policy.request_bytes {
                return Err(
                    "Credential value allowance exceeds the source request-frame budget".into(),
                );
            }
            if let Some(reference) = connection
                .settings
                .values
                .get(&requirement.field)
                .filter(|r| !r.is_empty())
            {
                kyubi_credentials::reference_parts(reference).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

/// Apply the package's channel contract to selected or retained inventory without
/// treating the inventory size as the connection's delivery selection budget.
/// Aggregate inventory admission belongs to the caller that owns the snapshot.
pub fn validate_catalog_channels(
    package: &InstalledAdapter,
    channels: &[kyubi_adapter_contract::adapter_source::WireChannel],
) -> Result<(), String> {
    for channel in channels {
        if !package
            .manifest
            .protocols
            .contains(&channel.protocol.namespace)
        {
            return Err("Selected protocol is not declared by this installed adapter".into());
        }
        package
            .manifest
            .validate_channel_settings(channel)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}
