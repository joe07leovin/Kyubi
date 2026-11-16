//! Package-declared device identity from existing settings. No I/O or driver dispatch.

/// Invalid declared physical identity, with value-redacted diagnostics.
#[derive(Debug, thiserror::Error)]
pub enum DeviceIdentityError {
    /// Invalid package declaration.
    #[error("{0}")]
    Declaration(&'static str),
    /// An explicit physical address is invalid.
    #[error("{0}")]
    Address(#[from] crate::fault_control::FaultControlError),
    /// A network URI could not be parsed.
    #[error("Invalid network device address")]
    Network(#[source] url::ParseError),
    /// Required address settings are not declared for this connection.
    #[error(
        "Device identity cannot be derived: package must declare its address settings, or set policy.device_address for this connection"
    )]
    MissingDeclaration,
    /// A declared address part is absent or unusable.
    #[error(
        "Device identity cannot be derived from setting {field}; review its address or set policy.device_address"
    )]
    Part {
        /// Declared field identity, never its value.
        field: String,
    },
    /// A declared network address part failed normalization.
    #[error(
        "Device identity cannot be derived from setting {field}; review its address or set policy.device_address"
    )]
    PartAddress {
        /// Declared field identity, never its value.
        field: String,
        /// Original parsing or address failure.
        #[source]
        source: Box<DeviceIdentityError>,
    },
    /// A declared unsigned address part is not a representable integer.
    #[error(
        "Device identity cannot be derived from setting {field}; review its address or set policy.device_address"
    )]
    PartNumber {
        /// Declared field identity, never its value.
        field: String,
        /// Integer parsing failure, without the input value.
        #[source]
        source: std::num::ParseIntError,
    },
    /// Structured identity encoding failed.
    #[error("Cannot encode device identity")]
    Encoding(#[source] serde_json::Error),
}

use crate::connection_setup::{SetupAdapter, SetupDraft, SetupField, SetupValueKind};
use serde::{Deserialize, Serialize};

/// One existing setting contributing to the physical device address.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Exact field ID from this package's setup declaration.
    pub field: String,
    /// Generic normalization, chosen by the package rather than the engine.
    pub kind: Kind,
    /// When declared, use the first item of a delimited setting (e.g. a preferred address).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_before: Option<String>,
}
/// Address normalization without interpreting a protocol or field name.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Canonical network host; ports, paths and transport options do not split a machine.
    NetworkHost,
    /// Exact trimmed text, such as a case-sensitive local device path.
    Text,
    /// ASCII case-insensitive text, such as a local device name.
    AsciiCaseless,
    /// Canonical whole-number address component.
    Unsigned,
}

/// Reject missing, repeated, secret or unusable declaration fields.
pub(crate) fn validate(parts: &[Part], fields: &[SetupField]) -> Result<(), &'static str> {
    let mut seen = std::collections::BTreeSet::new();
    for part in parts {
        if !seen.insert(&part.field)
            || part
                .first_before
                .as_ref()
                .is_some_and(|s| s.is_empty() || s.chars().any(char::is_control))
            || !fields.iter().any(|field| {
                field.id == part.field && !matches!(field.kind, SetupValueKind::Reference)
            })
        {
            return Err("Device identity must name distinct, declared, non-credential settings");
        }
    }
    Ok(())
}

/// Resolve once from the pinned package and captured settings, before launching a source.
/// An explicit override names devices which their connection cannot distinguish.
///
/// # Errors
/// The declaration or settings are invalid, an address part is missing or malformed, or the identity cannot be encoded.
pub fn address(
    setup: &SetupAdapter,
    settings: &SetupDraft,
    override_address: Option<&str>,
) -> Result<String, DeviceIdentityError> {
    if let Some(value) = override_address {
        return crate::fault_control::canonical_device_address(value)
            .map_err(DeviceIdentityError::Address);
    }
    setup.validate().map_err(DeviceIdentityError::Declaration)?;
    if setup.device_identity.is_empty() || settings.adapter != setup.id {
        return Err(DeviceIdentityError::MissingDeclaration);
    }
    let mut values = Vec::with_capacity(setup.device_identity.len());
    for part in &setup.device_identity {
        let invalid = || DeviceIdentityError::Part {
            field: part.field.clone(),
        };
        let value = settings.values.get(&part.field).ok_or_else(invalid)?.trim();
        let value = match &part.first_before {
            Some(separator) => value
                .split(separator.as_str())
                .next()
                .ok_or_else(invalid)?
                .trim(),
            None => value,
        };
        if value.is_empty() || value.chars().any(char::is_control) {
            return Err(invalid());
        }
        let value = match part.kind {
            Kind::NetworkHost => {
                network_host(value).map_err(|source| DeviceIdentityError::PartAddress {
                    field: part.field.clone(),
                    source: Box::new(source),
                })?
            }
            Kind::Text => value.to_owned(),
            Kind::AsciiCaseless => value.to_ascii_lowercase(),
            Kind::Unsigned => value
                .parse::<u64>()
                .map_err(|source| DeviceIdentityError::PartNumber {
                    field: part.field.clone(),
                    source,
                })?
                .to_string(),
        };
        values.push(value);
    }
    if values.len() == 1 && matches!(setup.device_identity[0].kind, Kind::NetworkHost) {
        Ok(values.remove(0))
    } else {
        // A structured key cannot collide through delimiters in an opaque address part.
        serde_json::to_string(&values).map_err(DeviceIdentityError::Encoding)
    }
}

fn network_host(value: &str) -> Result<String, DeviceIdentityError> {
    if value.parse::<std::net::IpAddr>().is_ok() {
        return crate::fault_control::canonical_device_address(value)
            .map_err(DeviceIdentityError::Address);
    }
    // Nested transport URI prefixes are still package data, not a driver list.
    let uri = match value.split_once("://") {
        Some((prefix, authority)) => format!(
            "{}://{authority}",
            prefix.rsplit(':').next().unwrap_or(prefix)
        ),
        None => format!("device://{value}"),
    };
    let mut uri = url::Url::parse(&uri).map_err(DeviceIdentityError::Network)?;
    // These are connection options, not separate network devices. Never admit inline login.
    uri.set_query(None);
    uri.set_fragment(None);
    crate::fault_control::canonical_device_address(uri.as_str())
        .map_err(DeviceIdentityError::Address)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (SetupAdapter, SetupDraft) {
        let setup: SetupAdapter = serde_json::from_value(serde_json::json!({
            "id":"fixture", "label":"Fixture", "description":"No device", "actions":[],
            "device_identity":[{"field":"where","kind":"network_host"}],
            "fields":[{"id":"where","label":"Where","help":"Address","required":true,"max_bytes":256},
                {"id":"unit","label":"Unit","help":"Address component","required":true,"max_bytes":64}]
        })).unwrap();
        let settings = SetupDraft {
            adapter: "fixture".into(),
            values: [
                ("where".into(), "tcp://PLC.Example.:100/path".into()),
                ("unit".into(), "002".into()),
            ]
            .into(),
        };
        (setup, settings)
    }
    #[test]
    fn equivalent_connection_settings_and_explicit_override_share_a_network_identity() {
        let (setup, mut settings) = fixture();
        for value in [
            "PLC.EXAMPLE.",
            "tcp://%70lc.example:100/",
            "https://plc.example:443/other",
            "family:tcp://plc.example:502?unit=2",
            "plc.example:123",
        ] {
            settings.values.insert("where".into(), value.into());
            assert_eq!(address(&setup, &settings, None).unwrap(), "plc.example");
        }
        assert_eq!(
            address(&setup, &settings, Some("plc.example:456")).unwrap(),
            "plc.example"
        );
        settings
            .values
            .insert("where".into(), "tcp://[::ffff:127.0.0.1]:100/".into());
        assert_eq!(address(&setup, &settings, None).unwrap(), "127.0.0.1");
        assert_eq!(
            address(&setup, &settings, Some("tcp://gateway-device-a")).unwrap(),
            "gateway-device-a"
        );
    }
    #[test]
    fn composite_local_device_and_unit_are_normalized_without_value_echo() {
        let (mut setup, mut settings) = fixture();
        setup.device_identity = serde_json::from_value(serde_json::json!([
            {"field":"where","kind":"ascii_caseless"}, {"field":"unit","kind":"unsigned"}]))
        .unwrap();
        settings.values.insert("where".into(), "COM5".into());
        let first = address(&setup, &settings, None).unwrap();
        settings.values.insert("where".into(), "com5".into());
        settings.values.insert("unit".into(), "2".into());
        assert_eq!(address(&setup, &settings, None).unwrap(), first);
        settings.values.insert("unit".into(), "3".into());
        assert_ne!(address(&setup, &settings, None).unwrap(), first);
        setup.device_identity[0].kind = Kind::Text;
        settings
            .values
            .insert("where".into(), "/dev/device-A".into());
        let first = address(&setup, &settings, None).unwrap();
        settings
            .values
            .insert("where".into(), "/dev/device-a".into());
        assert_ne!(address(&setup, &settings, None).unwrap(), first);
        settings.values.insert(
            "unit".into(),
            "private-canary-overflow-18446744073709551616".into(),
        );
        let error = address(&setup, &settings, None).unwrap_err();
        assert!(
            error.to_string().contains("unit") && !error.to_string().contains("private-canary")
        );
    }
    #[test]
    fn identity_declaration_is_required_and_cannot_reference_secrets_or_unknown_fields() {
        let (mut setup, mut settings) = fixture();
        setup.device_identity.clear();
        assert!(
            address(&setup, &settings, None)
                .unwrap_err()
                .to_string()
                .contains("policy.device_address")
        );
        assert_eq!(
            address(&setup, &settings, Some("manual-host")).unwrap(),
            "manual-host"
        );
        setup.device_identity = serde_json::from_value(serde_json::json!([
            {"field":"missing","kind":"text"}]))
        .unwrap();
        assert!(setup.validate().is_err());
        setup.device_identity[0].field = "where".into();
        setup.fields[0].kind = SetupValueKind::Reference;
        assert!(setup.validate().is_err());
        setup.fields[0].kind = SetupValueKind::Text;
        settings.values.remove("where");
        assert!(address(&setup, &settings, None).is_err());
        setup.device_identity.push(setup.device_identity[0].clone());
        assert!(setup.validate().is_err());
    }
    #[test]
    fn preferred_address_selection_is_declared_and_inline_credentials_are_refused() {
        let (mut setup, mut settings) = fixture();
        setup.device_identity[0].first_before = Some(",".into());
        settings
            .values
            .insert("where".into(), " tcp://HOST.:1, other:2 ".into());
        assert_eq!(address(&setup, &settings, None).unwrap(), "host");
        setup.device_identity[0].first_before = Some(String::new());
        assert!(setup.validate().is_err());
        setup.device_identity[0].first_before = None;
        for value in ["tcp://user:credential-canary@host", "", "host\nother"] {
            settings.values.insert("where".into(), value.into());
            assert!(
                !address(&setup, &settings, None)
                    .unwrap_err()
                    .to_string()
                    .contains("credential-canary")
            );
        }
    }
}
