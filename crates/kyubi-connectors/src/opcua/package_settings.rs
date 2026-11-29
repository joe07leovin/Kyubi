//! Native package declarations and conversion; no host code interprets these keys.
use super::{OpcUaDevice, SetupOptions, SourceReadSettings};
use kyubi_adapter_contract::{
    adapter_source::WireChannel,
    configuration::SecurityPolicy,
    connection_setup::{SetupAdapter, SetupDeclaration, SetupDraft},
};
use kyubi_core::{DeviceId, EdgeId};
use kyubi_opcua_common::secure::Policy;
use std::path::{Path, PathBuf};

pub(super) fn declaration(id: &str) -> Result<SetupAdapter, String> {
    let mut declared: SetupDeclaration =
        kyubi_source_process::data::toml("setup.toml", super::SETUP_DECLARATION)
            .map_err(|_| "Invalid native setup declaration")?;
    let security: SetupDeclaration = kyubi_source_process::data::toml(
        "package-security.toml",
        include_str!("package-security.toml"),
    )
    .map_err(|_| "Invalid native security declaration")?;
    declared.adapter.id = id.into();
    declared
        .adapter
        .fields
        .retain(|field| field.id != "id" && field.id != "trust_directory");
    declared.adapter.fields.extend(security.adapter.fields);
    declared.adapter.actions.extend(security.adapter.actions);
    declared.validate().map_err(str::to_owned)?;
    Ok(declared.adapter)
}
pub(super) fn credential_declarations(
    id: &str,
) -> Result<Vec<kyubi_credentials::CredentialDeclaration>, String> {
    use kyubi_credentials::{CredentialDeclaration, CredentialPurpose};
    let schema = declaration(id)?;
    [
        ("username", CredentialPurpose::Username),
        ("password", CredentialPurpose::Password),
    ]
    .into_iter()
    .map(|(name, purpose)| {
        let field = schema
            .fields
            .iter()
            .find(|field| field.id == name)
            .ok_or("Missing native credential declaration")?;
        Ok(CredentialDeclaration {
            field: name.into(),
            purpose,
            value_max_bytes: field.max_bytes,
        })
    })
    .collect()
}

pub(super) fn channel_declaration(id: &str) -> Result<SetupAdapter, String> {
    let mut declared: SetupDeclaration =
        kyubi_source_process::data::toml("source-setup.toml", super::SOURCE_SETUP_DECLARATION)
            .map_err(|_| "Invalid native channel declaration")?;
    declared.adapter.id = format!("{id}-channel");
    declared.validate().map_err(str::to_owned)?;
    Ok(declared.adapter)
}

/// Trusted invocation scope, independent of a network endpoint or adapter setting.
pub(super) struct Settings {
    pub adapter: String,
    pub source: DeviceId,
    pub edge: EdgeId,
    pub directory: PathBuf,
    pub security: SecurityPolicy,
}
impl Settings {
    pub fn device(
        &self,
        draft: &SetupDraft,
        channels: &[WireChannel],
    ) -> Result<OpcUaDevice, String> {
        declaration(&self.adapter)?
            .validate_draft_details(draft)
            .map_err(|error| error.to_string())?;
        if !self.directory.is_absolute() {
            return Err("Package state directory must be absolute".into());
        }
        let mut values = draft.values.clone();
        let endpoint = values.remove("endpoint").ok_or("Missing endpoint")?;
        let mode = values
            .remove("security_mode")
            .ok_or("Missing security mode")?;
        let policy = values
            .remove("security_policy")
            .ok_or("Missing security policy")?;
        let acknowledge = values
            .remove("acknowledge_insecure")
            .ok_or("Missing insecure acknowledgement")?;
        let username = values.remove("username").filter(|v| !v.is_empty());
        let password = values.remove("password").filter(|v| !v.is_empty());
        let options = SetupOptions::from_settings(&values)?;
        let mut builder = OpcUaDevice::builder(self.source.as_str(), endpoint);
        match mode.as_str() {
            "none" if acknowledge == "true" && policy == "strongest" => {},
            "sign" | "sign_and_encrypt" => {
                let encrypt = mode == "sign_and_encrypt";
                let pki = self.directory.join("pki");
                builder = if policy == "strongest" { builder.secured_strongest(encrypt, pki) }
                else {
                    let policy = Policy::PREFERENCE.into_iter().find(|candidate| candidate.name() == policy).ok_or("Unsupported security policy")?;
                    builder.secured(encrypt, policy, pki)
                };
            },
            _ => return Err("Unprotected transport requires explicit acknowledgement and no secured policy selection".into()),
        }
        builder = match (username, password) {
            (None, None) => builder,
            (Some(username), Some(password)) => builder.user(username, password),
            _ => return Err("Both login references are required".into()),
        };
        builder = options.apply(builder);
        for wire in channels {
            if wire.protocol.namespace != "opcua" {
                return Err("Unsupported channel namespace".into());
            }
            let channel = wire
                .source_channel(&self.source)
                .map_err(|_| "Invalid source channel")?;
            let read = if wire.settings.is_empty() {
                // Empty options mean the native adapter's established inheritance,
                // not a host-selected sampling or queue-size fallback.
                SourceReadSettings {
                    sampling_interval_ms: None,
                    queue_size: None,
                }
            } else {
                SourceReadSettings::from_settings(&wire.settings)?
            };
            builder = builder.read_channel(channel.address.as_str(), channel.encoding, read);
        }
        builder
            .build()
            .map_err(|_| "Native connection settings failed validation".into())
    }
    pub fn directory(&self) -> &Path {
        &self.directory
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_policy_requires_explicit_insecure_ack_and_owns_identity_location() {
        let temporary = tempfile::tempdir().unwrap();
        let settings = Settings {
            adapter: "independent-native-package".into(),
            source: DeviceId::new("source-a").unwrap(),
            edge: EdgeId::new("edge-a").unwrap(),
            directory: temporary.path().to_owned(),
            security: SecurityPolicy {
                validity_days: std::num::NonZeroU32::new(1).unwrap(),
                certificate_bytes: std::num::NonZeroUsize::new(4096).unwrap(),
            },
        };
        let declaration = declaration(&settings.adapter).unwrap();
        assert!(
            !declaration
                .fields
                .iter()
                .any(|field| field.id == "id" || field.id == "trust_directory")
        );
        let mut draft = declaration.initial_draft().unwrap();
        draft
            .values
            .insert("endpoint".into(), "opc.tcp://127.0.0.1:1".into());
        let secured = settings.device(&draft, &[]).unwrap();
        assert_eq!(
            secured.security.pki_dir(),
            Some(temporary.path().join("pki").as_path())
        );
        draft.values.insert("security_mode".into(), "none".into());
        assert!(settings.device(&draft, &[]).is_err());
        draft
            .values
            .insert("acknowledge_insecure".into(), "true".into());
        let plaintext = settings.device(&draft, &[]).unwrap();
        assert!(matches!(
            plaintext.security,
            super::super::Security::None(_)
        ));
        draft
            .values
            .insert("trust_directory".into(), "/outside-package".into());
        assert!(settings.device(&draft, &[]).is_err());
    }
}
