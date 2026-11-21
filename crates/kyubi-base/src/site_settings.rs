//! `[edge] site` through the shared reviewed settings revision: a person (or enrolment) changes
//! the site with `workspace settings export` / `apply`; the applied channels.toml is never edited.
use kyubi_adapter_contract::connection_setup::{
    ConfigurationSettingsOwner, SetupAdapter, SetupDeclaration, SetupDraft, SetupError,
};

const DECLARATION: &str = include_str!("site-settings.json");

fn failed(message: &str) -> impl FnOnce(toml::de::Error) -> SetupError + '_ {
    move |source| SetupError::Failed {
        message: message.into(),
        source: Box::new(source),
    }
}

/// Owner of the one `[edge] site` value; never the box id, log folder or anything else.
pub(crate) struct SiteOwner;
impl ConfigurationSettingsOwner for SiteOwner {
    fn declaration(&self) -> Result<SetupAdapter, SetupError> {
        let declaration: SetupDeclaration =
            serde_json::from_str(DECLARATION).map_err(|source| SetupError::Failed {
                message: "Invalid site settings declaration".into(),
                source: Box::new(source),
            })?;
        declaration.validate()?;
        Ok(declaration.adapter)
    }
    fn read(&self, configuration: &str) -> Result<SetupDraft, SetupError> {
        let document: toml::Value =
            toml::from_str(configuration).map_err(failed("Invalid captured configuration"))?;
        let site = document
            .get("edge")
            .and_then(|edge| edge.get("site"))
            .map(|site| site.as_str().ok_or("[edge] site must be text"))
            .transpose()?
            .unwrap_or_default();
        Ok(SetupDraft {
            adapter: self.declaration()?.id,
            values: [("site".into(), site.into())].into(),
        })
    }
    fn overlay(&self, configuration: &str, requested: &SetupDraft) -> Result<String, SetupError> {
        self.declaration()?.validate_draft_details(requested)?;
        let site = requested.values["site"].trim();
        let mut document: toml::Value =
            toml::from_str(configuration).map_err(failed("Invalid captured configuration"))?;
        let edge = document
            .get_mut("edge")
            .and_then(toml::Value::as_table_mut)
            .ok_or("The configuration has no [edge] section to hold a site")?;
        if site.is_empty() {
            edge.remove("site");
        } else {
            kyubi_core::EdgeId::new(site).map_err(|_| SetupError::Field {
                label: "Site".into(),
                reason: "use lower-case letters, digits and hyphens (1 to 64)",
            })?;
            edge.insert("site".into(), toml::Value::String(site.into()));
        }
        toml::to_string(&document).map_err(|source| SetupError::Failed {
            message: "Cannot overlay the site".into(),
            source: Box::new(source),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn site_is_read_set_cleared_and_hostile_values_are_refused() {
        let owner = SiteOwner;
        let base = "[edge]\nid = \"box-one\"\nlog_dir = \"raw\"\n";
        let mut draft = owner.read(base).unwrap();
        assert_eq!(draft.values["site"], "");
        draft.values.insert("site".into(), "plant-one".into());
        let set = owner.overlay(base, &draft).unwrap();
        assert_eq!(owner.read(&set).unwrap(), draft);
        let parsed: toml::Value = toml::from_str(&set).unwrap();
        assert_eq!(parsed["edge"]["id"].as_str(), Some("box-one"));
        assert_eq!(parsed["edge"]["log_dir"].as_str(), Some("raw"));
        draft.values.insert("site".into(), String::new());
        let cleared: toml::Value = toml::from_str(&owner.overlay(&set, &draft).unwrap()).unwrap();
        assert!(cleared["edge"].get("site").is_none());
        for hostile in [
            "Plant One",
            "plant\"\n[source]",
            "../../etc",
            "x'; DROP TABLE sites;--",
            &"a".repeat(65),
        ] {
            draft.values.insert("site".into(), hostile.into());
            assert!(owner.overlay(base, &draft).is_err(), "{hostile:?}");
        }
        draft.values.insert("site".into(), "plant-one".into());
        assert!(owner.overlay("[context]\n", &draft).is_err());
        assert!(owner.read("[edge]\nid = \"b\"\nsite = 3\n").is_err());
    }
}
