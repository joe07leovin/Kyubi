//! Settings metadata only: never links or exposes the native Write driver.
use crate::native_sdk::{SdkLimits, settings_fields};
use kyubi_adapter_contract::connection_setup::{
    ConfigurationSettingsOwner, SettingsActivation, SetupAdapter, SetupDeclaration, SetupDraft,
};
use serde::{Deserialize, Serialize};
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};
/// Independently identified settings owner, not a source implementation identity.
pub const OWNER_ID: &str = "kyubi-opcua-write-native";
/// Offline review is not a connection test, activation receipt or command approval.
pub const VALIDATION_NOTICE: &str = "Declared operating limits validated only. No device session, write, approval or trust was created. Restart the separate gateway with this reviewed workspace selected and inspect its active policy before executing commands.";
const TABLE: &str = "opcua_write";
include!(concat!(env!("OUT_DIR"), "/write_defaults.rs"));
fn editable_sdk(id: &str) -> bool {
    id.starts_with("sdk_")
        && !matches!(id, "sdk_publish_timeout_ms" | "sdk_min_publish_interval_ms")
}
fn schema() -> Result<&'static SetupAdapter, String> {
    static SCHEMA: OnceLock<Result<SetupAdapter, String>> = OnceLock::new();
    SCHEMA
        .get_or_init(|| {
            let mut declaration: SetupDeclaration =
                toml::from_str(include_str!("write-settings.toml"))
                    .map_err(|_| "Invalid write operating declaration")?;
            declaration.adapter.fields.extend(
                settings_fields(SettingsActivation::ExternalProcessRestart.notice())?
                    .into_iter()
                    .filter(|field| editable_sdk(&field.id)),
            );
            declaration.validate().map_err(str::to_owned)?;
            Ok(declaration.adapter)
        })
        .as_ref()
        .map_err(Clone::clone)
}
/// Captured one-attempt operating policy. This is never authorization to execute.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteSettings {
    /// Complete native SDK policy; Publish-only values retain frozen compatibility.
    pub sdk: SdkLimits,
    /// Maximum post-attempt disconnect wait, also bounded by the outer command (ms).
    pub disconnect_timeout_ms: u64,
}
impl Default for WriteSettings {
    fn default() -> Self {
        Self {
            sdk: SdkLimits {
                publish_timeout_ms: SdkLimits::legacy_019().publish_timeout_ms,
                min_publish_interval_ms: SdkLimits::legacy_019().min_publish_interval_ms,
                ..SdkLimits::default()
            },
            disconnect_timeout_ms: DEFAULT_DISCONNECT_MS,
        }
    }
}
impl WriteSettings {
    /// Frozen behavior of historical driver callers, independent of new defaults.
    pub const fn legacy_019() -> Self {
        Self {
            sdk: SdkLimits::legacy_019(),
            disconnect_timeout_ms: LEGACY_DISCONNECT_MS,
        }
    }
    /// Strict validation before any SDK client or command attempt is constructed.
    pub fn validate(self) -> Result<(), String> {
        self.sdk.validate()?;
        schema()?
            .validate_draft_details(&self.draft()?)
            .map_err(|error| error.to_string())?;
        if Instant::now()
            .checked_add(Duration::from_millis(self.disconnect_timeout_ms))
            .is_none()
        {
            return Err("Disconnect deadline exceeds platform representation".into());
        }
        Ok(())
    }
    /// Complete credential-free common file/form values.
    pub fn draft(self) -> Result<SetupDraft, String> {
        let mut values = self.sdk.values()?;
        values.retain(|id, _| editable_sdk(id));
        values.insert(
            "disconnect_timeout_ms".into(),
            self.disconnect_timeout_ms.to_string(),
        );
        Ok(SetupDraft {
            adapter: OWNER_ID.into(),
            values,
        })
    }
    /// One schema/validator for explicit file and terminal requests.
    pub fn from_draft(draft: &SetupDraft) -> Result<Self, String> {
        schema()?
            .validate_draft_details(draft)
            .map_err(|error| error.to_string())?;
        let mut complete = SdkLimits::legacy_019().values()?;
        for (id, value) in &draft.values {
            if editable_sdk(id) {
                complete.insert(id.clone(), value.clone());
            }
        }
        let sdk = SdkLimits::take_settings(&mut complete)?.ok_or("Missing SDK policy")?;
        let value = Self {
            sdk,
            disconnect_timeout_ms: draft.values["disconnect_timeout_ms"]
                .parse()
                .map_err(|_| "Invalid disconnect deadline")?,
        };
        value.validate()?;
        Ok(value)
    }
    /// Capture the explicit owned table or frozen absent historical behavior.
    pub fn from_document(document: &toml::Value) -> Result<Self, String> {
        let settings: Self = document
            .get(TABLE)
            .map(|table| {
                table
                    .clone()
                    .try_into()
                    .map_err(|_| "Provide the complete native write operating policy".to_owned())
            })
            .transpose()?
            .unwrap_or_else(Self::legacy_019);
        let legacy = SdkLimits::legacy_019();
        if settings.sdk.publish_timeout_ms != legacy.publish_timeout_ms
            || settings.sdk.min_publish_interval_ms != legacy.min_publish_interval_ms
        {
            return Err(
                "Publish-only settings are unsupported by the one-attempt command owner".into(),
            );
        }
        settings.validate()?;
        Ok(settings)
    }
}
/// Pure owner registered by the read UI without linking the device-write driver.
pub struct WriteSettingsOwner;
impl ConfigurationSettingsOwner for WriteSettingsOwner {
    fn activation(&self) -> SettingsActivation {
        SettingsActivation::ExternalProcessRestart
    }
    fn declaration(
        &self,
    ) -> Result<SetupAdapter, kyubi_adapter_contract::connection_setup::SetupError> {
        schema().cloned().map_err(Into::into)
    }
    fn read(
        &self,
        configuration: &str,
    ) -> Result<SetupDraft, kyubi_adapter_contract::connection_setup::SetupError> {
        let document: toml::Value = toml::from_str(configuration).map_err(|source| {
            kyubi_adapter_contract::connection_setup::SetupError::Failed {
                message: "Invalid captured configuration".into(),
                source: Box::new(source),
            }
        })?;
        WriteSettings::from_document(&document)?
            .draft()
            .map_err(Into::into)
    }
    fn overlay(
        &self,
        configuration: &str,
        requested: &SetupDraft,
    ) -> Result<String, kyubi_adapter_contract::connection_setup::SetupError> {
        let settings = WriteSettings::from_draft(requested)?;
        let mut document: toml::Value = toml::from_str(configuration).map_err(|source| {
            kyubi_adapter_contract::connection_setup::SetupError::Failed {
                message: "Invalid captured configuration".into(),
                source: Box::new(source),
            }
        })?;
        document
            .as_table_mut()
            .ok_or("Invalid configuration root")?
            .insert(
                TABLE.into(),
                toml::Value::try_from(settings).map_err(|source| {
                    kyubi_adapter_contract::connection_setup::SetupError::Failed {
                        message: "Invalid native write settings".into(),
                        source: Box::new(source),
                    }
                })?,
            );
        toml::to_string(&document).map_err(|source| {
            kyubi_adapter_contract::connection_setup::SetupError::Failed {
                message: "Cannot overlay native write settings".into(),
                source: Box::new(source),
            }
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn write_owner_shares_sdk_fields_file_validation_and_external_activation() {
        let owner = WriteSettingsOwner;
        let schema = owner.declaration().unwrap();
        assert_eq!(schema.id, OWNER_ID);
        assert_eq!(
            schema.initial_draft().unwrap(),
            WriteSettings::default().draft().unwrap()
        );
        assert_eq!(
            owner.activation(),
            SettingsActivation::ExternalProcessRestart
        );
        assert!(!schema.fields.iter().any(|field| matches!(
            field.id.as_str(),
            "sdk_publish_timeout_ms" | "sdk_min_publish_interval_ms"
        )));
        let base = "[edge]\nid='write-policy-check'\n[kokonoe]\npassword='env:NEVER_RESOLVE'\n";
        let mut requested = owner.read(base).unwrap();
        requested
            .values
            .insert("disconnect_timeout_ms".into(), "7".into());
        requested
            .values
            .insert("sdk_max_incoming_chunk_size".into(), "24576".into());
        let overlay = owner.overlay(base, &requested).unwrap();
        assert_eq!(owner.read(&overlay).unwrap(), requested);
        assert_eq!(
            toml::from_str::<toml::Value>(&overlay).unwrap()["kokonoe"]["password"].as_str(),
            Some("env:NEVER_RESOLVE")
        );
        let captured = WriteSettings::from_draft(&requested).unwrap();
        assert_eq!(captured.disconnect_timeout_ms, 7);
        assert_eq!(captured.sdk.max_incoming_chunk_size, 24576);
        for (key, value) in [
            ("disconnect_timeout_ms", "0"),
            ("sdk_max_chunk_count", "0"),
            ("unknown", "1"),
        ] {
            let mut invalid = requested.clone();
            invalid.values.insert(key.into(), value.into());
            assert!(owner.overlay(base, &invalid).is_err());
        }
        requested.values.remove("sdk_max_array_length");
        assert!(owner.overlay(base, &requested).is_err());
        assert!(
            owner
                .read("[opcua_write]\ndisconnect_timeout_ms=7\n")
                .is_err()
        );
        assert_eq!(
            WriteSettings::from_document(&toml::from_str(base).unwrap()).unwrap(),
            WriteSettings::legacy_019()
        );
    }
}
