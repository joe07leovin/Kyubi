//! Captured native SDK policy. Absent historical policy uses a frozen compatibility asset.
use kyubi_adapter_contract::connection_setup::{
    SetupAdapter, SetupDeclaration, SetupDraft, SetupField,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::OnceLock,
    time::{Duration, Instant},
};

/// Complete SDK policy document version; future versions require an explicit reader.
pub const SDK_POLICY_VERSION: u32 = 1;
/// UACP minimum for the current RSA/None profile (Part 6, Hello).
const MIN_RSA_CHUNK_BYTES: u64 = 8192;
const PREFIX: &str = "sdk_";
/// Owned native SDK field template; consumers supply activation guidance.
pub const SDK_DECLARATION_TEMPLATE: &str = include_str!("native-sdk-policy.toml");
/// Compose the same SDK requirements with the actual consumer's activation boundary.
pub fn settings_fields(activation: &str) -> Result<Vec<SetupField>, String> {
    let mut fields = schema()?.fields.clone();
    for field in &mut fields {
        field.help = field.help.replace("${activation}", activation);
    }
    Ok(fields)
}

/// Complete requested SDK policy; missing or unknown fields never fall back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SdkLimits {
    /// Policy document version, not a mutable operating value.
    pub version: u32,
    /// Elements accepted in one decoded array (elements).
    pub max_array_length: u64,
    /// Bytes accepted in one decoded string (bytes).
    pub max_string_length: u64,
    /// Bytes accepted in one decoded byte string (bytes).
    pub max_byte_string_length: u64,
    /// Finite chunks accepted in one response; zero unlimited is unsupported (chunks).
    pub max_chunk_count: u64,
    /// Largest sent chunk; current RSA/None transport profile requires at least 8192 bytes (bytes).
    pub max_chunk_size: u64,
    /// Largest received chunk; current RSA/None transport profile requires at least 8192 bytes (bytes).
    pub max_incoming_chunk_size: u64,
    /// Finite unencrypted response body limit; zero unlimited is unsupported (bytes).
    pub max_message_size: u64,
    /// Requested channel lifetime; the server may revise it (ms).
    pub channel_lifetime_ms: u64,
    /// Requested server inactivity lease, separate from local service deadlines; the server may revise it (ms).
    pub session_lease_ms: u64,
    /// SDK request deadline, also bounded by the existing outer operation timeout (ms).
    pub request_timeout_ms: u64,
    /// SDK Publish service deadline, separate from generic service requests (ms).
    pub publish_timeout_ms: u64,
    /// Minimum SDK Publish batching interval; zero disables this extra batching delay (ms).
    pub min_publish_interval_ms: u64,
}
include!(concat!(env!("OUT_DIR"), "/sdk_defaults.rs"));
impl Default for SdkLimits {
    fn default() -> Self {
        DEFAULT_SDK_LIMITS
    }
}
fn schema() -> Result<&'static SetupAdapter, String> {
    static SCHEMA: OnceLock<Result<SetupAdapter, String>> = OnceLock::new();
    SCHEMA
        .get_or_init(|| {
            let mut declaration: SetupDeclaration = toml::from_str(SDK_DECLARATION_TEMPLATE)
                .map_err(|_| "Invalid native SDK declaration")?;
            declaration
                .adapter
                .fields
                .retain(|field| field.id.starts_with(PREFIX));
            declaration.adapter.actions.clear();
            declaration.validate().map_err(str::to_owned)?;
            Ok(declaration.adapter)
        })
        .as_ref()
        .map_err(Clone::clone)
}
impl SdkLimits {
    /// Absent old configurations retain this frozen interpretation, not today's defaults.
    pub const fn legacy_019() -> Self {
        LEGACY_SDK_LIMITS
    }
    /// Declared machine values for the existing common form and review action.
    pub fn values(self) -> Result<BTreeMap<String, String>, String> {
        let table = toml::Value::try_from(self)
            .map_err(|_| "SDK values exceed their integer representation")?;
        table
            .as_table()
            .ok_or("Invalid SDK policy")?
            .iter()
            .filter(|(key, _)| key.as_str() != "version")
            .map(|(key, value)| {
                Ok((
                    format!("{PREFIX}{key}"),
                    value
                        .as_integer()
                        .ok_or("Invalid SDK whole number")?
                        .to_string(),
                ))
            })
            .collect()
    }
    /// Validate declared bounds, fixed wire constraints and target-platform representation.
    pub fn validate(self) -> Result<(), String> {
        if self.version != SDK_POLICY_VERSION {
            return Err("Unsupported native SDK policy version".into());
        }
        let schema = schema()?;
        schema
            .validate_draft_details(&SetupDraft {
                adapter: schema.id.clone(),
                values: self.values()?,
            })
            .map_err(|error| error.to_string())?;
        if self.max_chunk_size < MIN_RSA_CHUNK_BYTES
            || self.max_incoming_chunk_size < MIN_RSA_CHUNK_BYTES
        {
            return Err(format!(
                "Native RSA/None chunk buffers must be at least {MIN_RSA_CHUNK_BYTES} bytes"
            ));
        }
        for bytes in [
            self.max_chunk_size,
            self.max_incoming_chunk_size,
            self.max_message_size,
            self.max_string_length,
            self.max_byte_string_length,
        ] {
            let value =
                usize::try_from(bytes).map_err(|_| "SDK byte budget exceeds platform capacity")?;
            if value > isize::MAX as usize {
                return Err(
                    "SDK byte budget exceeds contiguous allocation representation on this platform"
                        .into(),
                );
            }
        }
        usize::try_from(self.max_array_length)
            .map_err(|_| "SDK array budget exceeds platform capacity")?;
        usize::try_from(self.max_chunk_count)
            .map_err(|_| "SDK chunk count exceeds platform capacity")?;
        for ms in [
            self.channel_lifetime_ms,
            self.session_lease_ms,
            self.request_timeout_ms,
            self.publish_timeout_ms,
            self.min_publish_interval_ms,
        ] {
            if Instant::now()
                .checked_add(Duration::from_millis(ms))
                .is_none()
            {
                return Err("SDK timer exceeds platform representation".into());
            }
        }
        Ok(())
    }
    /// Read the complete SDK table or its frozen historical interpretation.
    pub fn from_document(device: &toml::Table) -> Result<Self, String> {
        let value = match device.get("sdk") {
            Some(value) => value
                .clone()
                .try_into()
                .map_err(|_| "Provide a complete versioned sdk policy without unknown fields")?,
            None => Self::legacy_019(),
        };
        value.validate()?;
        Ok(value)
    }
    /// Remove and validate the complete SDK field group from a shared form.
    pub fn take_settings(settings: &mut BTreeMap<String, String>) -> Result<Option<Self>, String> {
        let keys = settings
            .keys()
            .filter(|key| key.starts_with(PREFIX))
            .cloned()
            .collect::<Vec<_>>();
        if keys.is_empty() {
            return Ok(None);
        }
        let schema = schema()?;
        let mut table = toml::Table::new();
        table.insert(
            "version".into(),
            toml::Value::Integer(i64::from(SDK_POLICY_VERSION)),
        );
        for key in keys {
            if !schema.fields.iter().any(|field| field.id == key) {
                return Err("Unknown native SDK setting".into());
            }
            let value = settings
                .remove(&key)
                .ok_or("SDK setting disappeared")?
                .parse::<i64>()
                .map_err(|_| "SDK settings require whole numbers")?;
            table.insert(key[PREFIX.len()..].into(), toml::Value::Integer(value));
        }
        let value: Self = toml::Value::Table(table)
            .try_into()
            .map_err(|_| "Provide the complete native SDK settings group")?;
        value.validate()?;
        Ok(Some(value))
    }
    /// Inject a previously validated snapshot; each consumer validates before connecting.
    pub fn apply(self, builder: opcua::client::ClientBuilder) -> opcua::client::ClientBuilder {
        builder
            .max_array_length(self.max_array_length as usize)
            .max_string_length(self.max_string_length as usize)
            .max_byte_string_length(self.max_byte_string_length as usize)
            .max_chunk_count(self.max_chunk_count as usize)
            .max_chunk_size(self.max_chunk_size as usize)
            .max_incoming_chunk_size(self.max_incoming_chunk_size as usize)
            .max_message_size(self.max_message_size as usize)
            .channel_lifetime(self.channel_lifetime_ms as u32)
            .session_timeout(self.session_lease_ms as u32)
            .request_timeout(Duration::from_millis(self.request_timeout_ms))
            .publish_timeout(Duration::from_millis(self.publish_timeout_ms))
            .min_publish_interval(Duration::from_millis(self.min_publish_interval_ms))
    }
    /// Labelled SDK values for structured diagnostics; contains no identity or credentials.
    pub fn summary(self) -> String {
        let Ok(values) = self.values() else {
            return "Invalid native SDK policy".into();
        };
        let Ok(schema) = schema() else {
            return "Invalid native SDK declaration".into();
        };
        schema
            .fields
            .iter()
            .map(|field| {
                let unit = match &field.kind {
                    kyubi_adapter_contract::connection_setup::SetupValueKind::Unsigned {
                        unit,
                        ..
                    } => unit.as_str(),
                    _ => "",
                };
                format!(
                    "{}: {} {unit}",
                    field.label,
                    values.get(&field.id).map_or("", String::as_str)
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "test fixtures are valid by construction"
)]
mod tests {
    use super::*;
    #[test]
    fn each_consumer_gets_the_same_sdk_fields_with_its_own_activation_guidance() {
        let requested = SdkLimits::default().values().unwrap();
        for activation in ["Read worker handover", "Restart the isolated gateway"] {
            let fields = settings_fields(activation).unwrap();
            assert_eq!(fields.len(), requested.len());
            for field in fields {
                assert!(field.help.contains(activation));
                assert!(!field.help.contains("${activation}"));
                assert_eq!(
                    field.default.as_deref(),
                    Some(requested[&field.id].as_str())
                );
            }
        }
    }
}
