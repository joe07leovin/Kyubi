//! File-owned appearance settings over the shared declared editor and review action.
use kyubi_adapter_contract::connection_setup::*;
use kyubi_presentation::appearance::Appearance;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::Write,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

/// Bundled asset; also the frozen interpretation of absent legacy semantic tokens.
pub const DEFAULTS: &str = include_str!("../../../config/tui.toml");
/// Stable component identity, independent of any source adapter.
pub const OWNER: &str = "kyubi-appearance";

/// Parse the same validated model used by file and terminal consumers.
pub fn parse(text: &str) -> Result<Appearance, String> {
    let mut appearance: Appearance = crate::input::parse_toml(text).map_err(|e| e.to_string())?;
    appearance.validate().map_err(str::to_owned)?;
    if appearance.semantic.is_none() {
        let defaults: Appearance = crate::input::parse_toml(DEFAULTS).map_err(|e| e.to_string())?;
        appearance.semantic = defaults.semantic;
    }
    Ok(appearance)
}

fn flatten(prefix: &str, value: &toml::Value, output: &mut BTreeMap<String, String>) {
    if let Some(table) = value.as_table() {
        for (key, value) in table {
            let key = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}__{key}")
            };
            flatten(&key, value, output);
        }
    } else {
        output.insert(
            prefix.into(),
            value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string()),
        );
    }
}

/// Pure presentation-settings declaration; storage is owned by FileEdit.
pub struct AppearanceOwner {
    /// Shared host document/text admission bound, captured before editing.
    pub input_limit: NonZeroUsize,
}
impl ConfigurationSettingsOwner for AppearanceOwner {
    fn activation(&self) -> SettingsActivation {
        SettingsActivation::TerminalReopen
    }
    fn declaration(
        &self,
    ) -> Result<SetupAdapter, kyubi_adapter_contract::connection_setup::SetupError> {
        let draft = self.read(DEFAULTS)?;
        // The shared admission contract sums field maxima. Divide the captured
        // whole-form budget rather than granting that whole budget to every field.
        let field_limit = NonZeroUsize::new(self.input_limit.get() / draft.values.len())
            .ok_or("Appearance form cannot fit the configured input budget")?;
        Ok(SetupAdapter {
            device_identity: Vec::new(),
            id: OWNER.into(), label: "Kyubi appearance".into(),
            description: "Branding, domain colors and semantic colors. Saved to workspace tui.toml; reopen Kyubi to activate. RGB: [red, green, blue]; named semantic colors also supported.".into(),
            fields: draft.values.into_iter().map(|(id, value)| {
                let kind = if id == "logo_min_width" {
                    SetupValueKind::Unsigned { min: 0, max: u16::MAX.into(), unit: "columns".into() }
                } else { SetupValueKind::Text };
                SetupField { draft: None, label: id.replace("__", " / ").replace('_', " "),
                    help: if id == "logo" { "Single-line artwork; empty hides the logo.".into() }
                        else if id.starts_with("semantic__") { "RGB triplet [0..255, 0..255, 0..255] or default/red/green/yellow/cyan/magenta/blue/white/black/gray. Severity is distinct from domain hue.".into() }
                        else { "Appearance only; reopen the terminal after saving. Existing collector and data are unaffected.".into() },
                    required: id != "logo", max_bytes: field_limit, kind, default: Some(value), id, apply: None }
            }).collect(), actions: Vec::new(),
        })
    }
    fn read(
        &self,
        configuration: &str,
    ) -> Result<SetupDraft, kyubi_adapter_contract::connection_setup::SetupError> {
        let value = toml::Value::try_from(parse(configuration)?).map_err(|source| {
            kyubi_adapter_contract::connection_setup::SetupError::Failed {
                message: source.to_string(),
                source: Box::new(source),
            }
        })?;
        let mut values = BTreeMap::new();
        flatten("", &value, &mut values);
        Ok(SetupDraft {
            adapter: OWNER.into(),
            values,
        })
    }
    fn overlay(
        &self,
        configuration: &str,
        requested: &SetupDraft,
    ) -> Result<String, kyubi_adapter_contract::connection_setup::SetupError> {
        self.declaration()?.validate_draft_details(requested)?;
        let mut value = toml::Value::try_from(parse(configuration)?).map_err(|source| {
            kyubi_adapter_contract::connection_setup::SetupError::Failed {
                message: source.to_string(),
                source: Box::new(source),
            }
        })?;
        for (key, text) in &requested.values {
            let mut parts = key.split("__");
            let first = parts.next().ok_or("Missing appearance field")?;
            let (table, key) = if let Some(second) = parts.next() {
                (
                    value.get_mut(first).ok_or("Missing appearance section")?,
                    second,
                )
            } else {
                (&mut value, first)
            };
            let old = table.get_mut(key).ok_or("Unknown appearance field")?;
            *old = if key == "logo_min_width" {
                toml::Value::Integer(text.parse().map_err(|source| {
                    kyubi_adapter_contract::connection_setup::SetupError::Failed {
                        message: "Enter a whole column count".into(),
                        source: Box::new(source),
                    }
                })?)
            } else if first == "colors"
                || key.ends_with("color")
                || key.starts_with("header_")
                || first == "semantic"
            {
                if text.trim_start().starts_with('[') {
                    let wrapper: toml::Value =
                        toml::from_str(&format!("value = {text}")).map_err(|source| {
                            kyubi_adapter_contract::connection_setup::SetupError::Failed {
                                message: "Enter an RGB triplet".into(),
                                source: Box::new(source),
                            }
                        })?;
                    wrapper.get("value").ok_or("Missing color")?.clone()
                } else {
                    toml::Value::String(text.clone())
                }
            } else {
                toml::Value::String(text.clone())
            };
        }
        let encoded = toml::to_string(&value).map_err(|source| {
            kyubi_adapter_contract::connection_setup::SetupError::Failed {
                message: source.to_string(),
                source: Box::new(source),
            }
        })?;
        parse(&encoded)?;
        Ok(encoded)
    }
}

/// One exact file baseline, reused by CLI candidates and F1 forms.
#[derive(Clone)]
pub struct FileEdit {
    path: PathBuf,
    baseline: Option<Vec<u8>>,
    /// Effective opening document, including the explicit absent-file bootstrap.
    pub document: String,
    /// Digest of exact opening bytes, or an explicit absent-file baseline.
    pub revision: String,
    limit: NonZeroUsize,
}
fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
impl FileEdit {
    /// Capture without modifying an absent file. Invalid existing files never fall back.
    pub fn open(path: PathBuf, limit: NonZeroUsize) -> Result<Self, String> {
        let baseline = match crate::input::read_bounded(&path, limit) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("Cannot read appearance file: {e}")),
        };
        let document = match &baseline {
            Some(bytes) => std::str::from_utf8(bytes)
                .map_err(|_| "Appearance must be UTF-8")?
                .to_owned(),
            None => DEFAULTS.into(),
        };
        parse(&document)?;
        let revision = baseline
            .as_ref()
            .map_or_else(|| "absent".into(), |bytes| digest(bytes));
        Ok(Self {
            path,
            baseline,
            document,
            revision,
            limit,
        })
    }
    /// Validate candidate and exact baseline without making it active.
    pub fn review(
        &self,
        owner: &dyn ConfigurationSettingsOwner,
        draft: &SetupDraft,
    ) -> Result<(String, String), String> {
        self.check()?;
        let candidate = owner
            .overlay(&self.document, draft)
            .map_err(|error| error.to_string())?;
        if candidate.len() > self.limit.get() {
            return Err("Appearance candidate exceeds configured input bound".into());
        }
        let review = digest(
            &serde_json::to_vec(&(
                &self.path,
                &self.revision,
                &candidate,
                owner.declaration().map_err(|error| error.to_string())?,
            ))
            .map_err(|e| e.to_string())?,
        );
        Ok((candidate, review))
    }
    fn check(&self) -> Result<(), String> {
        let current = match crate::input::read_bounded(&self.path, self.limit) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("Cannot recheck appearance: {e}")),
        };
        if current != self.baseline {
            return Err(
                "Appearance changed; reopen and review again. Your candidate is retained.".into(),
            );
        }
        Ok(())
    }
    /// Publish only the exact reviewed candidate under the existing file lease.
    pub fn confirm(
        &self,
        owner: &dyn ConfigurationSettingsOwner,
        draft: &SetupDraft,
        expected: &str,
    ) -> Result<(), String> {
        let _lease = kyubi_fs::FileLease::acquire(&self.path)
            .map_err(|e| format!("Appearance is owned by another writer: {e}"))?;
        let (candidate, review) = self.review(owner, draft)?;
        if expected != review {
            return Err("Appearance review changed; review again".into());
        }
        // Lease ownership makes one sibling temporary name sufficient for cooperating writers.
        // create_new refuses leftovers rather than overwriting recovery evidence.
        let temp = self.path.with_extension("toml.pending");
        {
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp).map_err(|e| format!("Cannot create appearance candidate; inspect any existing .pending file: {e}"))?;
            kyubi_fs::owner_only(&temp).map_err(|e| e.to_string())?;
            file.write_all(candidate.as_bytes())
                .and_then(|()| file.sync_all())
                .map_err(|e| e.to_string())?;
            drop(file);
            self.check()?;
            kyubi_fs::rename(&temp, &self.path).map_err(|e| e.to_string())?;
            kyubi_fs::sync_dir(self.path.parent().unwrap_or(Path::new("."))).map_err(|e| format!("Appearance replacement occurred but sync failed; outcome uncertain, reread before retry: {e}"))?;
            Ok(())
        }
    }
}
