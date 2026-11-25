//! The site's schema, naming and dictionary packs (`[context]`, `[naming]`, `[dictionary]`
//! packs) and the values new tags start with (`[context.defaults]`) through the shared reviewed settings revision: the signed set-up Form stores the
//! schema a person chose, with its template's naming and dictionary, never by editing
//! channels.toml. A pack folder already configured is kept; none configured means the packs
//! shipped beside the program.
use kyubi_adapter_contract::connection_setup::{
    ConfigurationSettingsOwner, SetupAdapter, SetupDeclaration, SetupDraft, SetupError,
};

const DECLARATION: &str = include_str!("schema-settings.json");
/// Each field and the configuration table whose one-pack selection it is.
const TABLES: [(&str, &str); 3] = [
    ("schema", "context"),
    ("naming", "naming"),
    ("dictionary", "dictionary"),
];

fn failed(message: &str) -> impl FnOnce(toml::de::Error) -> SetupError + '_ {
    move |source| SetupError::Failed {
        message: message.into(),
        source: Box::new(source),
    }
}

/// A pack id: letters, digits, dot, hyphen and underscore.
fn pack_id(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Owner of the three pack selections; never their folders, defaults or anything else.
pub(crate) struct SchemaOwner;
impl ConfigurationSettingsOwner for SchemaOwner {
    fn declaration(&self) -> Result<SetupAdapter, SetupError> {
        let declaration: SetupDeclaration =
            serde_json::from_str(DECLARATION).map_err(|source| SetupError::Failed {
                message: "Invalid schema settings declaration".into(),
                source: Box::new(source),
            })?;
        declaration.validate()?;
        Ok(declaration.adapter)
    }
    fn read(&self, configuration: &str) -> Result<SetupDraft, SetupError> {
        let document: toml::Value =
            toml::from_str(configuration).map_err(failed("Invalid captured configuration"))?;
        let mut values = std::collections::BTreeMap::new();
        for (field, table) in TABLES {
            let packs = document
                .get(table)
                .and_then(|t| t.get("packs"))
                .map(|p| p.as_array().ok_or("a packs selection must be a list"))
                .transpose()?
                .cloned()
                .unwrap_or_default();
            let first = match packs.as_slice() {
                [] => String::new(),
                [one] => one.as_str().ok_or("a pack id must be text")?.to_owned(),
                // Several packs are configured by hand; the Form's one-pack field leaves them be.
                _ => return Err(format!("[{table}] selects several packs").into()),
            };
            values.insert(field.to_owned(), first);
        }
        let defaults = document
            .get("context")
            .and_then(|t| t.get("defaults"))
            .map(|d| d.as_table().ok_or("[context.defaults] must be a table"))
            .transpose()?
            .cloned()
            .unwrap_or_default();
        let mut pairs = Vec::new();
        for (field, value) in &defaults {
            let value = value.as_str().ok_or("a default must be text")?;
            pairs.push(format!("{field}={value}"));
        }
        values.insert("defaults".into(), pairs.join(";"));
        Ok(SetupDraft {
            adapter: self.declaration()?.id,
            values,
        })
    }
    fn overlay(&self, configuration: &str, requested: &SetupDraft) -> Result<String, SetupError> {
        self.declaration()?.validate_draft_details(requested)?;
        let mut document: toml::Value =
            toml::from_str(configuration).map_err(failed("Invalid captured configuration"))?;
        let root = document
            .as_table_mut()
            .ok_or("The configuration is not a table")?;
        for (field, table) in TABLES {
            let id = requested.values.get(field).map_or("", |v| v.trim());
            if !id.is_empty() && !pack_id(id) {
                return Err(SetupError::Field {
                    label: field.into(),
                    reason: "use a pack id: letters, digits, dots, hyphens and underscores",
                });
            }
            let packs = toml::Value::Array(
                (!id.is_empty())
                    .then(|| toml::Value::String(id.into()))
                    .into_iter()
                    .collect(),
            );
            match root.get_mut(table) {
                Some(toml::Value::Table(t)) => {
                    t.insert("packs".into(), packs);
                }
                Some(_) => return Err(format!("[{table}] is not a table").into()),
                None if id.is_empty() => {}
                None => {
                    root.insert(
                        table.into(),
                        toml::Value::Table([("packs".to_owned(), packs)].into_iter().collect()),
                    );
                }
            }
        }
        let mut defaults = toml::Table::new();
        for pair in requested
            .values
            .get("defaults")
            .map_or("", String::as_str)
            .split(';')
            .filter(|p| !p.trim().is_empty())
        {
            let (field, value) = pair.split_once('=').ok_or(SetupError::Field {
                label: "Defaults".into(),
                reason: "write each default as field=value",
            })?;
            let (field, value) = (field.trim(), value.trim());
            if !pack_id(field) || value.is_empty() || value.chars().any(char::is_control) {
                return Err(SetupError::Field {
                    label: "Defaults".into(),
                    reason: "a default is a field name and a value of plain text",
                });
            }
            defaults.insert(field.into(), toml::Value::String(value.into()));
        }
        match root.get_mut("context") {
            Some(toml::Value::Table(t)) if defaults.is_empty() => {
                t.remove("defaults");
            }
            Some(toml::Value::Table(t)) => {
                t.insert("defaults".into(), toml::Value::Table(defaults));
            }
            Some(_) => return Err("[context] is not a table".into()),
            None if defaults.is_empty() => {}
            None => {
                root.insert(
                    "context".into(),
                    toml::Value::Table(
                        [
                            ("packs".to_owned(), toml::Value::Array(vec![])),
                            ("defaults".to_owned(), toml::Value::Table(defaults)),
                        ]
                        .into_iter()
                        .collect(),
                    ),
                );
            }
        }
        toml::to_string(&document).map_err(|source| SetupError::Failed {
            message: "Cannot overlay the schema".into(),
            source: Box::new(source),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn packs_are_read_set_kept_beside_their_folders_and_hostile_ids_refused() {
        let owner = SchemaOwner;
        let base = "[edge]\nid = \"box-one\"\n\n[context]\ndirectory = \"packs\"\npacks = []\n";
        let mut draft = owner.read(base).unwrap();
        assert!(draft.values.values().all(String::is_empty));
        draft.values.insert("schema".into(), "isa95".into());
        draft.values.insert("naming".into(), "industrial".into());
        draft.values.insert("dictionary".into(), "ONT-001".into());
        draft
            .values
            .insert("defaults".into(), "site=Example Plant".into());
        let set = owner.overlay(base, &draft).unwrap();
        assert_eq!(owner.read(&set).unwrap(), draft);
        let parsed: toml::Value = toml::from_str(&set).unwrap();
        assert_eq!(parsed["context"]["directory"].as_str(), Some("packs"));
        assert_eq!(
            parsed["context"]["defaults"]["site"].as_str(),
            Some("Example Plant")
        );
        assert_eq!(parsed["edge"]["id"].as_str(), Some("box-one"));
        let mut bad = draft.clone();
        for hostile in ["site", "../x=1", "site=a\nb"] {
            bad.values.insert("defaults".into(), hostile.into());
            assert!(owner.overlay(base, &bad).is_err(), "{hostile:?}");
        }
        for hostile in ["isa 95", "../../etc", "a\"\n[source]", &"a".repeat(65)] {
            draft.values.insert("schema".into(), hostile.into());
            assert!(owner.overlay(base, &draft).is_err(), "{hostile:?}");
        }
        assert!(owner.read("[context]\npacks = [\"a\", \"b\"]\n").is_err());
    }
}
