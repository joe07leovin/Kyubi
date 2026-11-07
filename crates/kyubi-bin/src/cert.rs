//! `kyubi cert create --device <id>`: create the client certificate
//! of a secured OPC UA device, ready to give to the PLC's owner (ADR 0008,
//! "Security").
//!
//! What to do with it goes to standard output; the certificate itself is a
//! file in the device's `pki_dir`.

use std::path::Path;

use kyubi_connectors::opcua::{application_uri, create_client_certificate};

use crate::browse::find;
use crate::cli::CertCreateArgs;

/// Runs `cert create`.
pub fn create(config: &Path, args: &CertCreateArgs) -> anyhow::Result<()> {
    let channels = crate::workspace::load_for_edit(config)?;
    let device = find(&channels.opcua, &args.device)?;
    let edge = channels.edge_id(args.edge.as_deref())?;
    let days = lifetime(crate::settings::effective(config)?, args.days)?;
    let _identity_lock = if let Some(pki) = device.security.pki_dir() {
        crate::mapping_bundle::create_dir_durable(pki)?;
        Some(crate::mapping_export::lock_destination(&pki.join("setup"))?)
    } else {
        None
    };
    let cert = create_client_certificate(device, &edge, days, args.replace)?;
    println!(
        "Created the client certificate of OPC UA device {:?}.

  Certificate: {}
  Thumbprint:  {}
  Application: {}
  Valid until: {}
  Private key: {} (owner only; never leaves this machine)

Give the certificate file to the owner of {} and ask them to trust it for a
user with read rights only. Server certificates this device sees are put in
{}/rejected/ until you move them to {}/trusted/.",
        device.id.as_str(),
        cert.cert.display(),
        cert.thumbprint,
        application_uri(device, &edge),
        cert.not_after_text,
        cert.key.display(),
        device.endpoint.as_str(),
        pki(device),
        pki(device),
    );
    Ok(())
}

fn pki(device: &kyubi_connectors::opcua::OpcUaDevice) -> String {
    device
        .security
        .pki_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

/// Reuse the complete shared policy validator before any identity paths are created.
fn lifetime(
    mut policy: kyubi_core::configuration::ConfigurationPolicy,
    requested: Option<u32>,
) -> anyhow::Result<u32> {
    policy.validate()?;
    if let Some(days) = requested {
        policy.security.validity_days = std::num::NonZeroU32::new(days)
            .ok_or_else(|| anyhow::anyhow!("Certificate lifetime must be positive days"))?;
        anyhow::ensure!(
            days <= policy.admission.max_lifetime_days.get(),
            "Certificate lifetime exceeds configured admission.max_lifetime_days ({})",
            policy.admission.max_lifetime_days
        );
        policy.validate()?;
    }
    Ok(policy.security.validity_days.get())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // Disposable fixtures.
    use super::*;
    #[test]
    fn desired_lifetime_and_explicit_override_share_admission() {
        let mut policy = crate::settings::bootstrap();
        assert_eq!(
            lifetime(policy, None).unwrap(),
            kyubi_connectors::opcua::DEFAULT_VALIDITY_DAYS
        );
        policy.security.validity_days = std::num::NonZeroU32::new(14).unwrap();
        assert_eq!(lifetime(policy, None).unwrap(), 14);
        assert_eq!(lifetime(policy, Some(21)).unwrap(), 21);
        assert!(lifetime(policy, Some(0)).is_err());
        assert!(lifetime(policy, Some(policy.admission.max_lifetime_days.get() + 1)).is_err());
        policy.security.validity_days =
            std::num::NonZeroU32::new(policy.admission.max_lifetime_days.get() + 1).unwrap();
        assert!(
            lifetime(policy, Some(21)).is_err(),
            "an explicit value does not mask an invalid stored policy"
        );
    }
    #[test]
    fn reviewed_file_policy_reaches_certificate_and_invalid_values_leave_identity_untouched() {
        use crate::cli::SettingsCommand;
        use kyubi_config::document::Document;
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        let pki = dir.path().join("pki");
        let state = dir.path().join("state");
        let text = format!(
            r#"[edge]
id = "cert-policy-test"
state_dir = {state}
[[opcua.device]]
id = "certificate"
endpoint = "opc.tcp://127.0.0.1:4840"
security = {{ mode = "sign_and_encrypt" }}
pki_dir = {pki}
"#,
            state = toml::Value::String(state.to_string_lossy().into_owned()),
            pki = toml::Value::String(pki.to_string_lossy().into_owned())
        );
        std::fs::write(&config, &text).unwrap();
        let mut args = CertCreateArgs {
            device: "certificate".into(),
            edge: None,
            days: Some(0),
            replace: false,
        };
        assert!(create(&config, &args).is_err());
        assert!(!pki.exists(), "bad lifetime must not create identity paths");
        let file = dir.path().join("policy.toml");
        crate::settings::command(&config, &SettingsCommand::Export { file: file.clone() }).unwrap();
        let mut document = Document::parse(&std::fs::read(&file).unwrap()).unwrap();
        document.policy.security.validity_days = std::num::NonZeroU32::new(14).unwrap();
        let bytes = document.encode().unwrap();
        std::fs::write(&file, &bytes).unwrap();
        crate::settings::command(&config, &SettingsCommand::Review { file: file.clone() }).unwrap();
        crate::settings::command(
            &config,
            &SettingsCommand::Import {
                file,
                review: Document::review_digest(bytes.as_bytes()).to_string(),
                by: Some("certificate-test".into()),
            },
        )
        .unwrap();
        args.days = None;
        let before = crate::log_view::now().get();
        create(&config, &args).unwrap();
        let after = crate::log_view::now().get();
        let channels = crate::workspace::load_for_edit(&config).unwrap();
        let cert =
            kyubi_connectors::opcua::read_client_certificate(&channels.opcua.devices[0]).unwrap();
        let expected = 14 * 86400 * 1000;
        // X.509 timestamps have whole-second precision.
        assert!(cert.not_after.get() >= before + expected - 1000);
        assert!(cert.not_after.get() <= after + expected);
        let certificate = std::fs::read(&cert.cert).unwrap();
        let key = std::fs::read(&cert.key).unwrap();
        assert!(
            create(&config, &args).is_err(),
            "replacement is never implicit"
        );
        args.days = Some(0);
        assert!(create(&config, &args).is_err());
        assert_eq!(std::fs::read(&cert.cert).unwrap(), certificate);
        assert_eq!(std::fs::read(&cert.key).unwrap(), key);
        // Existing invalid policy is an error even with an explicit operation override.
        std::fs::write(
            state.join(crate::settings::FILE),
            b"corrupt disposable store",
        )
        .unwrap();
        args.days = Some(21);
        assert!(create(&config, &args).is_err());
        assert_eq!(std::fs::read(&cert.cert).unwrap(), certificate);
        assert_eq!(std::fs::read(&cert.key).unwrap(), key);
        assert_eq!(std::fs::read_to_string(config).unwrap(), text);
    }
}
