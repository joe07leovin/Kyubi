//! Adapter-owned HTTP admission policy, captured once; no host storage or network I/O.
use kyubi_adapter_contract::connection_setup::{
    ConfigurationSettingsOwner, SetupAdapter, SetupDeclaration, SetupDraft,
};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
/// Independently identified native JSON ingress operating owner.
pub const OWNER_ID: &str = "kyubi-json-ingress-native";
/// Declared fields, validation and defaults used by file and terminal forms.
pub const SETTINGS_DECLARATION: &str = include_str!("server-settings.json");
include!(concat!(env!("OUT_DIR"), "/ingress_defaults.rs"));
/// Non-secret operating limits; captured once at explicit ingress launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JsonIngressSettings {
    /// Most approved dataset/instance pairs in one launch profile (sources).
    pub max_sources: u64,
    /// Complete HTTP request-header allowance (bytes).
    pub header_max_bytes: u64,
    /// Body allocation allowance below the versioned wire ceiling (bytes).
    pub body_max_bytes: u64,
    /// Environment-variable reference allowance in a launch profile (bytes).
    pub secret_ref_max_bytes: u64,
}
impl Default for JsonIngressSettings {
    fn default() -> Self {
        DEFAULT_INGRESS_SETTINGS
    }
}
fn schema() -> Result<&'static SetupAdapter, String> {
    static SCHEMA: OnceLock<Result<SetupAdapter, String>> = OnceLock::new();
    SCHEMA
        .get_or_init(|| {
            let declaration: SetupDeclaration = serde_json::from_str(SETTINGS_DECLARATION)
                .map_err(|_| "Invalid ingress settings declaration")?;
            declaration.validate()?;
            Ok(declaration.adapter)
        })
        .as_ref()
        .map_err(Clone::clone)
}
impl JsonIngressSettings {
    /// Express this snapshot through the shared scalar form schema.
    pub fn draft(self) -> Result<SetupDraft, String> {
        Ok(SetupDraft {
            adapter: schema()?.id.clone(),
            values: [
                ("max_sources".into(), self.max_sources.to_string()),
                ("header_max_bytes".into(), self.header_max_bytes.to_string()),
                ("body_max_bytes".into(), self.body_max_bytes.to_string()),
                (
                    "secret_ref_max_bytes".into(),
                    self.secret_ref_max_bytes.to_string(),
                ),
            ]
            .into(),
        })
    }
    /// Validate a complete explicit request; missing/unknown fields are errors.
    pub fn from_draft(draft: &SetupDraft) -> Result<Self, String> {
        schema()?
            .validate_draft_details(draft)
            .map_err(|error| error.to_string())?;
        let read = |key: &str| {
            draft.values[key]
                .parse::<u64>()
                .map_err(|_| "Invalid ingress whole number".to_owned())
        };
        let settings = Self {
            max_sources: read("max_sources")?,
            header_max_bytes: read("header_max_bytes")?,
            body_max_bytes: read("body_max_bytes")?,
            secret_ref_max_bytes: read("secret_ref_max_bytes")?,
        };
        settings.validate()?;
        Ok(settings)
    }
    /// Check declared ranges, native allocation representation and wire envelope.
    pub fn validate(self) -> Result<(), String> {
        schema()?
            .validate_draft_details(&self.draft()?)
            .map_err(|error| error.to_string())?;
        for count in [
            self.max_sources,
            self.header_max_bytes,
            self.body_max_bytes,
            self.secret_ref_max_bytes,
        ] {
            isize::try_from(count)
                .map_err(|_| "Ingress budget exceeds this platform's allocation range")?;
        }
        if self.body_max_bytes > crate::MAX_BODY_BYTES as u64 {
            return Err("Ingress body budget exceeds the supported wire envelope".into());
        }
        Ok(())
    }
    /// Shared profile/listener admission, before credentials or network effects.
    pub fn validate_sources<'a>(
        self,
        sources: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<(), &'static str> {
        self.validate()
            .map_err(|_| "invalid business ingress limits")?;
        let mut count = 0usize;
        for (scope, instance) in sources {
            if count >= self.max_sources as usize {
                return Err("business sources exceed configured admission");
            }
            kyubi_adapter_contract::submission::IdentityPart::new(scope.to_owned())
                .map_err(|_| "invalid business source")?;
            kyubi_adapter_contract::submission::IdentityPart::new(instance.to_owned())
                .map_err(|_| "invalid business source")?;
            count += 1;
        }
        if count == 0 {
            return Err("business ingress requires an approved source");
        }
        Ok(())
    }
    /// Capture the adapter-owned table, retaining legacy defaults when absent.
    pub fn from_document(document: &toml::Value) -> Result<Self, String> {
        let value: Self = document
            .get("json_ingress")
            .map(|v| {
                v.clone()
                    .try_into()
                    .map_err(|_| "Invalid native ingress limits".to_owned())
            })
            .transpose()?
            .unwrap_or_default();
        value.validate()?;
        Ok(value)
    }
}
/// Existing ingress policy owner; this is not an adapter installation or listener start.
pub struct JsonIngressSettingsOwner;
impl ConfigurationSettingsOwner for JsonIngressSettingsOwner {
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
        JsonIngressSettings::from_document(&document)?
            .draft()
            .map_err(Into::into)
    }
    fn overlay(
        &self,
        configuration: &str,
        requested: &SetupDraft,
    ) -> Result<String, kyubi_adapter_contract::connection_setup::SetupError> {
        let settings = JsonIngressSettings::from_draft(requested)?;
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
                "json_ingress".into(),
                toml::Value::try_from(settings).map_err(|source| {
                    kyubi_adapter_contract::connection_setup::SetupError::Failed {
                        message: "Invalid ingress limits".into(),
                        source: Box::new(source),
                    }
                })?,
            );
        toml::to_string(&document).map_err(|source| {
            kyubi_adapter_contract::connection_setup::SetupError::Failed {
                message: "Cannot overlay ingress limits".into(),
                source: Box::new(source),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn declaration_defaults_file_overlay_and_strict_validation_share_one_owner() {
        let owner = JsonIngressSettingsOwner;
        let schema = owner.declaration().unwrap();
        assert_eq!(schema.id, OWNER_ID);
        assert_eq!(
            schema.initial_draft().unwrap(),
            DEFAULT_INGRESS_SETTINGS.draft().unwrap()
        );
        let original = "[edge]\nid='test'\n[kokonoe]\npassword='env:DO_NOT_RESOLVE'\n";
        let mut draft = owner.read(original).unwrap();
        for (key, value) in [
            ("max_sources", "1"),
            ("header_max_bytes", "256"),
            ("body_max_bytes", "1024"),
            ("secret_ref_max_bytes", "64"),
        ] {
            draft.values.insert(key.into(), value.into());
        }
        let overlaid = owner.overlay(original, &draft).unwrap();
        assert_eq!(owner.read(&overlaid).unwrap(), draft);
        let parsed: toml::Value = toml::from_str(&overlaid).unwrap();
        assert_eq!(
            parsed["kokonoe"]["password"].as_str(),
            Some("env:DO_NOT_RESOLVE")
        );
        let settings = JsonIngressSettings::from_draft(&draft).unwrap();
        assert_eq!(settings.header_max_bytes, 256);
        draft.values.insert(
            "body_max_bytes".into(),
            (crate::MAX_BODY_BYTES + 1).to_string(),
        );
        assert!(owner.overlay(original, &draft).is_err());
        draft.values.insert("body_max_bytes".into(), "0".into());
        assert!(owner.overlay(original, &draft).is_err());
        draft.values.remove("body_max_bytes");
        assert!(owner.overlay(original, &draft).is_err());
        assert!(owner.read("[json_ingress]\nunknown=1\n").is_err());
        assert!(owner.read("[json_ingress]\nmax_sources=0\n").is_err());
        assert_eq!(
            owner.activation(),
            kyubi_adapter_contract::connection_setup::SettingsActivation::CollectorRestart
        );
    }
}
