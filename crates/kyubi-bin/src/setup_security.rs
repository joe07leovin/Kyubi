//! OPC UA setup preparation. Explicit reviews never disable certificate checks.
use super::*;
use kyubi_core::connection_setup::{SetupReport, SetupReview};
use opcua::crypto::{CertificateStore, X509};
use std::io::Write as _;

#[derive(Clone)]
pub(super) struct ObservedCertificate {
    draft: ConnectionPreviewDraft,
    file: PathBuf,
    digest: String,
}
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
fn bounded_certificate(path: &Path) -> anyhow::Result<Vec<u8>> {
    let limit = settings()?.certificate_bytes.get();
    if std::fs::metadata(path)?.len() > limit as u64 {
        anyhow::bail!("Certificate exceeds the setup byte budget");
    }
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        anyhow::bail!("Certificate exceeds the setup byte budget");
    }
    Ok(bytes)
}
pub(super) fn observed(
    draft: &ConnectionPreviewDraft,
    error: &anyhow::Error,
) -> Option<ObservedCertificate> {
    let kyubi_connectors::opcua::SessionError::ServerCertificateUntrusted { file, .. } =
        error.downcast_ref()?
    else {
        return None;
    };
    let bytes = bounded_certificate(file).ok()?;
    Some(ObservedCertificate {
        draft: draft.clone(),
        file: file.clone(),
        digest: mapping_commit::digest_of(&bytes),
    })
}
fn device(
    config: &Path,
    draft: &ConnectionPreviewDraft,
) -> anyhow::Result<(kyubi_connectors::opcua::OpcUaDevice, kyubi_core::EdgeId)> {
    validate_connection_endpoint(&draft.endpoint)?;
    if !Path::new(&draft.trust_directory).is_absolute() {
        anyhow::bail!("Use an absolute PKI directory");
    }
    let device = kyubi_connectors::opcua::OpcUaDevice::builder(&draft.id, &draft.endpoint)
        .secured_strongest(true, &draft.trust_directory)
        .build()?;
    Ok((device, Channels::load(config)?.edge_id(None)?))
}
fn server(
    draft: &ConnectionPreviewDraft,
    observed: Option<&ObservedCertificate>,
) -> anyhow::Result<(Vec<u8>, X509, PathBuf)> {
    let observed = observed
        .filter(|observed| observed.draft == *draft)
        .ok_or_else(|| {
            anyhow!("Test these exact settings first to capture the server certificate")
        })?;
    let store = CertificateStore::new(Path::new(&draft.trust_directory));
    let file = observed.file.canonicalize()?;
    if file.parent() != Some(store.rejected_certs_dir().canonicalize()?.as_path()) {
        anyhow::bail!("Observed certificate is outside this identity's rejected directory");
    }
    let bytes = bounded_certificate(&file)?;
    if mapping_commit::digest_of(&bytes) != observed.digest {
        anyhow::bail!("Observed certificate changed; test and review again");
    }
    let certificate = X509::from_der(&bytes)?;
    let name = CertificateStore::cert_file_name(&certificate);
    if name.contains(['/', '\\', ':']) {
        anyhow::bail!("Certificate cannot be represented as a safe trust-store file name");
    }
    let target = store.trusted_certs_dir().join(name);
    if target.try_exists()? && bounded_certificate(&target)? != bytes {
        anyhow::bail!("Existing trusted certificate differs; replacement is refused");
    }
    Ok((bytes, certificate, target))
}
pub(super) fn review(
    config: &Path,
    draft: &ConnectionPreviewDraft,
    action: &str,
    observed: Option<&ObservedCertificate>,
) -> anyhow::Result<SetupReview> {
    let (device, edge) = device(config, draft)?;
    let store = CertificateStore::new(Path::new(&draft.trust_directory));
    let cert = store.own_certificate_path();
    let key = store.own_private_key_path();
    let mut details = vec![
        ("Endpoint".into(), draft.endpoint.clone()),
        ("Identity directory".into(), draft.trust_directory.clone()),
    ];
    let fingerprint;
    let summary;
    match action {
        "client_identity" => {
            if cert.try_exists()? != key.try_exists()? {
                anyhow::bail!(
                    "Incomplete existing identity; repair it explicitly. Setup will not overwrite a certificate or private key"
                );
            }
            if cert.try_exists()? {
                let bytes = bounded_certificate(&cert)?;
                let certificate = X509::from_der(&bytes)?;
                certificate.is_application_uri_valid(&kyubi_connectors::opcua::application_uri(
                    &device, &edge,
                ))?;
                fingerprint = mapping_commit::digest_of(&bytes);
                summary = "Show existing client certificate (no replacement)";
                details.push(("SHA-256".into(), fingerprint.clone()));
                details.push(("Valid from".into(), certificate.not_before()?.to_rfc3339()));
                details.push(("Valid until".into(), certificate.not_after()?.to_rfc3339()));
            } else {
                fingerprint = "new-identity".into();
                summary = "Create local client identity";
            }
            details.extend([
                ("Public certificate to give the PLC owner".into(),cert.display().to_string()),
                ("Private key".into(),"Stays local with owner-only access; never export it".into()),
                ("Application URI".into(),kyubi_connectors::opcua::application_uri(&device,&edge)),
                ("Configured lifetime for new certificates (days)".into(),settings()?.validity_days.to_string()),
                ("Next step".into(),"Ask the PLC owner to trust the public certificate for read-only access, then test. Kyubi cannot approve its client on the PLC.".into()),
            ]);
        }
        "trust_server" => {
            let (bytes, _, _) = server(draft, observed)?;
            let metadata = kyubi_connectors::opcua::inspect_server_certificate(
                &device,
                &bytes,
                crate::log_view::now(),
            )?;
            fingerprint = mapping_commit::digest_of(&bytes);
            summary = "Review server certificate before trusting";
            details.extend([
                ("Subject".into(),metadata.subject),("SHA-256".into(),fingerprint.clone()),
                ("SHA-1 (PLC display)".into(),metadata.thumbprint),
                ("Valid from".into(),metadata.not_before),("Valid until".into(),metadata.not_after),
                ("Required verification".into(),"Compare SHA-256 with the PLC owner over an independent channel before confirming.".into()),
                ("Scope".into(),"Trust this exact certificate for this identity. Hostname, expiry, application URI and policy checks remain enabled; test again afterwards.".into()),
            ]);
        }
        _ => anyhow::bail!("Unknown setup action"),
    }
    let digest = mapping_commit::digest_of(&serde_json::to_vec(&(
        action,
        &draft.id,
        &draft.endpoint,
        &draft.trust_directory,
        mapping_commit::digest_of(config_text(config)?.as_bytes()),
        fingerprint,
        settings()?.validity_days.get(),
        cert.try_exists()?,
        key.try_exists()?,
    ))?);
    Ok(SetupReview {
        digest,
        report: SetupReport {
            summary: summary.into(),
            details,
        },
    })
}
fn receipt(
    config: &Path,
    draft: &ConnectionPreviewDraft,
    action: &str,
    digest: &str,
    phase: &str,
    certificate_sha256: Option<&str>,
) -> anyhow::Result<PathBuf> {
    let bytes = serde_json::to_vec_pretty(
        &serde_json::json!({"version":1,"actor":crate::mapping_history::who(None)?.to_string(),"at_ms":crate::log_view::now().get(),
        "adapter":"opcua","connection":draft.id,"endpoint":draft.endpoint,"action":action,"review_digest":digest,"phase":phase,"certificate_sha256":certificate_sha256}),
    )?;
    let directory = crate::state::dir(config).join("security-setup-receipts");
    mapping_bundle::create_dir_durable(&directory)?;
    let path = directory.join(format!("{}.json", mapping_commit::digest_of(&bytes)));
    if !path.try_exists()? {
        crate::mapping_export::write_atomically(&path, &bytes)?;
    }
    kyubi_fs::sync_dir(&directory)?;
    Ok(path)
}
pub(super) fn execute(
    config: &Path,
    draft: &ConnectionPreviewDraft,
    action: &str,
    expected: &str,
    observed: Option<&ObservedCertificate>,
) -> anyhow::Result<SetupReport> {
    if review(config, draft, action, observed)?.digest != expected {
        anyhow::bail!("Identity, certificate or settings changed; review again");
    }
    // Creating the reviewed directory is local preparation, never source trust.
    mapping_bundle::create_dir_durable(Path::new(&draft.trust_directory))?;
    let _identity =
        crate::mapping_export::lock_destination(&Path::new(&draft.trust_directory).join("setup"))?;
    let reviewed = review(config, draft, action, observed)?;
    if reviewed.digest != expected {
        anyhow::bail!("Identity, certificate or settings changed; review again");
    }
    let approved = receipt(
        config,
        draft,
        action,
        expected,
        "approved",
        observed.map(|value| value.digest.as_str()),
    )?;
    match action {
        "client_identity" => {
            let (device, edge) = device(config, draft)?;
            let store = CertificateStore::new(Path::new(&draft.trust_directory));
            if !store.own_certificate_path().try_exists()? {
                kyubi_connectors::opcua::create_client_certificate(
                    &device,
                    &edge,
                    settings()?.validity_days.get(),
                    false,
                )?;
                for path in [store.own_certificate_path(), store.own_private_key_path()] {
                    std::fs::OpenOptions::new()
                        .write(true)
                        .open(&path)?
                        .sync_all()
                        .with_context(|| {
                            format!("Cannot sync generated identity file {}", path.display())
                        })?;
                    kyubi_fs::sync_dir(
                        path.parent()
                            .ok_or_else(|| anyhow!("Missing identity directory"))?,
                    )?;
                }
                kyubi_fs::sync_dir(Path::new(&draft.trust_directory))?;
            }
        }
        "trust_server" => {
            let (bytes, _, target) = server(draft, observed)?;
            mapping_bundle::create_dir_durable(
                target
                    .parent()
                    .ok_or_else(|| anyhow!("Missing trust directory"))?,
            )?;
            if !target.try_exists()? {
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)?;
                file.write_all(&bytes)?;
                file.sync_all()?;
                kyubi_fs::sync_dir(
                    target
                        .parent()
                        .ok_or_else(|| anyhow!("Missing trust directory"))?,
                )?;
            }
            let rejected = &observed
                .ok_or_else(|| anyhow!("Missing observed certificate"))?
                .file;
            if bounded_certificate(rejected)? != bytes {
                anyhow::bail!("Rejected certificate changed; inspect trust state before retrying");
            }
            std::fs::remove_file(rejected)?;
            kyubi_fs::sync_dir(
                rejected
                    .parent()
                    .ok_or_else(|| anyhow!("Missing rejected directory"))?,
            )?;
        }
        _ => anyhow::bail!("Unknown setup action"),
    }
    let fingerprint = if action == "client_identity" {
        mapping_commit::digest_of(&bounded_certificate(
            &CertificateStore::new(Path::new(&draft.trust_directory)).own_certificate_path(),
        )?)
    } else {
        observed
            .ok_or_else(|| anyhow!("Missing observed certificate"))?
            .digest
            .clone()
    };
    let completed=receipt(config,draft,action,expected,"completed",Some(&fingerprint)).map_err(|error|anyhow!("Local action may have completed but its receipt failed; inspect before retrying: {error}"))?;
    let mut report = if action == "client_identity" {
        review(config, draft, action, observed)?.report
    } else {
        reviewed.report
    };
    report.summary = "Local preparation completed; test the connection next".into();
    report
        .details
        .push(("Approval receipt".into(), approved.display().to_string()));
    report
        .details
        .push(("Completion receipt".into(), completed.display().to_string()));
    Ok(report)
}
