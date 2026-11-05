//! Composition wiring for OPC UA's shared certificate-preparation capability.
use super::*;
use kyubi_core::connection_setup::{SetupReport, SetupReview};
use kyubi_security::{Action, Context, Limits, ObservedMaterial, Preparation};

pub(super) type ObservedCertificate = ObservedMaterial;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub validity_days: std::num::NonZeroU32,
    pub certificate_bytes: std::num::NonZeroUsize,
}
fn settings() -> anyhow::Result<Settings> {
    #[derive(Deserialize)]
    struct File {
        security: Settings,
    }
    Ok(toml::from_str::<File>(include_str!("../assets/opcua-setup.toml"))?.security)
}
fn profile(
    config: &Path,
    draft: &ConnectionPreviewDraft,
) -> anyhow::Result<kyubi_connectors::opcua::OpcUaCertificateProfile> {
    validate_connection_endpoint(&draft.endpoint)?;
    if !Path::new(&draft.trust_directory).is_absolute() {
        anyhow::bail!("Use an absolute PKI directory");
    }
    let device = kyubi_connectors::opcua::OpcUaDevice::builder(&draft.id, &draft.endpoint)
        .secured_strongest(true, &draft.trust_directory)
        .build()?;
    Ok(kyubi_connectors::opcua::OpcUaCertificateProfile::new(
        device,
        Channels::load(config)?.edge_id(None)?,
    )?)
}
fn preparation(config: &Path, draft: &ConnectionPreviewDraft) -> anyhow::Result<Preparation> {
    let settings = settings()?;
    Ok(Preparation {
        context: Context {
            adapter: "opcua".into(),
            connection: draft.id.clone(),
            endpoint: draft.endpoint.clone(),
            config_digest: mapping_commit::digest_of(config_text(config)?.as_bytes()),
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
        settings().ok()?.certificate_bytes,
    )
    .ok()
}
pub(super) fn review(
    config: &Path,
    draft: &ConnectionPreviewDraft,
    requested: &str,
    observed: Option<&ObservedCertificate>,
) -> anyhow::Result<SetupReview> {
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
