//! Composition wiring for OPC UA's shared certificate-preparation capability.
use super::*;
use kyubi_core::connection_setup::{SetupReport, SetupReview};
use kyubi_security::{Action, Context, Limits, ObservedMaterial, Preparation};

pub(super) type ObservedCertificate = ObservedMaterial;
fn profile(
    config: &Path,
    draft: &ConnectionPreviewDraft,
) -> anyhow::Result<kyubi_connectors::opcua::OpcUaCertificateProfile> {
    validate_connection_endpoint(&draft.endpoint)?;
    if !Path::new(&draft.trust_directory).is_absolute() {
        anyhow::bail!("Use an absolute PKI directory");
    }
    let options = kyubi_connectors::opcua::SetupOptions::from_settings(&draft.adapter_settings)
        .map_err(anyhow::Error::msg)?;
    let device = options
        .apply(
            kyubi_connectors::opcua::OpcUaDevice::builder(&draft.id, &draft.endpoint)
                .secured_strongest(true, &draft.trust_directory),
        )
        .build()?;
    Ok(kyubi_connectors::opcua::OpcUaCertificateProfile::new(
        device,
        Channels::load(config)?.edge_id(None)?,
    )?)
}
fn preparation(config: &Path, draft: &ConnectionPreviewDraft) -> anyhow::Result<Preparation> {
    let snapshot = crate::settings::load(config)?;
    let settings = snapshot.policy.security;
    Ok(Preparation {
        context: Context {
            adapter: "opcua".into(),
            connection: draft.id.clone(),
            endpoint: draft.endpoint.clone(),
            config_digest: mapping_commit::digest_of(&serde_json::to_vec(&(
                config_text(config)?,
                snapshot.revision.to_string(),
                &draft.adapter_settings,
            ))?),
            actor: crate::mapping_history::who(None)?.to_string(),
            now_ms: crate::log_view::now().get(),
        },
        limits: Limits {
            certificate_bytes: settings.certificate_bytes,
            validity_days: settings.validity_days,
        },
        receipts: crate::state::dir(config).join("security-setup-receipts"),
    })
}
fn action(value: &str) -> anyhow::Result<Action> {
    Ok(Action::try_from(value)?)
}
pub(super) fn observed(
    config: &Path,
    draft: &ConnectionPreviewDraft,
    error: &anyhow::Error,
) -> Option<ObservedCertificate> {
    let kyubi_connectors::opcua::SessionError::ServerCertificateUntrusted { file, .. } =
        error.downcast_ref()?
    else {
        return None;
    };
    ObservedMaterial::capture(
        &profile(config, draft).ok()?,
        file,
        crate::settings::load(config)
            .ok()?
            .policy
            .security
            .certificate_bytes,
    )
    .ok()
}
pub(super) fn review(
    config: &Path,
    draft: &ConnectionPreviewDraft,
    requested: &str,
    observed: Option<&ObservedCertificate>,
) -> anyhow::Result<SetupReview> {
    if matches!(action(requested)?, Action::TrustServer) && observed.is_none() {
        anyhow::bail!(
            "No server certificate has been observed yet. Return to connection settings and Test connection first; then review the observed certificate and compare its fingerprint with the server owner before trusting it."
        );
    }
    Ok(preparation(config, draft)?.review(
        &profile(config, draft)?,
        action(requested)?,
        observed,
    )?)
}
pub(super) fn execute(
    config: &Path,
    draft: &ConnectionPreviewDraft,
    requested: &str,
    digest: &str,
    observed: Option<&ObservedCertificate>,
) -> anyhow::Result<SetupReport> {
    Ok(preparation(config, draft)?.execute(
        &profile(config, draft)?,
        action(requested)?,
        digest,
        observed,
    )?)
}
