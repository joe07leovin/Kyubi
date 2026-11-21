//! Adapter profile inputs for explicit identity creation, never automatic rotation.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::OnceLock};

const PREFIX: &str = "certificate_subject_";
// X.509 countryName carries an ISO country code, not an arbitrary place name.
const COUNTRY_CODE_BYTES: usize = 2;

/// Public client-certificate subject metadata; contains no private material.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CertificateSubject {
    pub(super) common_name: String,
    pub(super) organization: String,
    pub(super) organizational_unit: String,
    pub(super) country: String,
    pub(super) state: String,
}
impl Default for CertificateSubject {
    fn default() -> Self {
        super::config::default_certificate_subject()
    }
}
impl CertificateSubject {
    /// Same declared bounds for native configuration, file review and the form.
    pub fn validate(&self) -> Result<(), String> {
        static SCHEMA: OnceLock<
            Result<kyubi_adapter_contract::connection_setup::SetupAdapter, String>,
        > = OnceLock::new();
        let schema = SCHEMA
            .get_or_init(|| {
                let declaration: kyubi_adapter_contract::connection_setup::SetupDeclaration =
                    kyubi_source_process::data::toml("setup.toml", super::SETUP_DECLARATION)
                        .map_err(|_| "Invalid certificate subject declaration")?;
                declaration.validate()?;
                let mut adapter = declaration.adapter;
                adapter.fields.retain(|field| field.id.starts_with(PREFIX));
                // This is a subject-only form, not a connection/device declaration.
                adapter.device_identity.clear();
                adapter.actions.clear();
                Ok(adapter)
            })
            .as_ref()
            .map_err(Clone::clone)?;
        let values = self.values();
        schema
            .validate_draft_details(&kyubi_adapter_contract::connection_setup::SetupDraft {
                adapter: schema.id.clone(),
                values: values.clone(),
            })
            .map_err(|error| error.to_string())?;
        if values
            .values()
            .any(|value| value.chars().any(char::is_control))
        {
            return Err("Certificate subject fields must not contain control characters".into());
        }
        if self.country.len() != COUNTRY_CODE_BYTES
            || !self
                .country
                .bytes()
                .all(|value| value.is_ascii_alphabetic())
        {
            return Err("Certificate country must contain two ASCII letters".into());
        }
        Ok(())
    }
    /// Public requested profile metadata for labelled review; no current-material claim.
    pub fn summary(&self) -> String {
        let values = self.values();
        let mut lines = vec![
            "Certificate subject: next explicit creation only; existing material stays unchanged"
                .into(),
        ];
        for (key, label) in super::config::certificate_subject_labels() {
            if let Some(value) = values.get(&format!("{PREFIX}{key}")) {
                let value = if value.is_empty() {
                    if matches!(*key, "common_name" | "organizational_unit") {
                        "generated edge/device name"
                    } else {
                        "not supplied"
                    }
                } else {
                    value
                };
                lines.push(format!("{label}: {value}"));
            }
        }
        lines.join("\n")
    }
    /// Declared form names, preserving blank generated-name requests.
    pub fn values(&self) -> BTreeMap<String, String> {
        [
            ("common_name", &self.common_name),
            ("organization", &self.organization),
            ("organizational_unit", &self.organizational_unit),
            ("country", &self.country),
            ("state", &self.state),
        ]
        .into_iter()
        .map(|(field, value)| (format!("{PREFIX}{field}"), value.clone()))
        .collect()
    }
    pub(super) fn take_settings(
        values: &mut BTreeMap<String, String>,
    ) -> Result<Option<Self>, String> {
        let mut table = toml::Table::new();
        for key in Self::default().values().keys() {
            if let Some(value) = values.remove(key) {
                table.insert(
                    key.strip_prefix(PREFIX)
                        .ok_or("Invalid subject field")?
                        .into(),
                    toml::Value::String(value),
                );
            }
        }
        if table.is_empty() {
            return Ok(None);
        }
        let subject: Self = toml::Value::Table(table)
            .try_into()
            .map_err(|_| "Invalid certificate subject settings")?;
        subject.validate()?;
        Ok(Some(subject))
    }
    pub(super) fn common_name<'a>(&'a self, generated: &'a str) -> &'a str {
        if self.common_name.is_empty() {
            generated
        } else {
            &self.common_name
        }
    }
    pub(super) fn organizational_unit<'a>(&'a self, generated: &'a str) -> &'a str {
        if self.organizational_unit.is_empty() {
            generated
        } else {
            &self.organizational_unit
        }
    }
}
