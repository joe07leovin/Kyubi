//! Signed site wording changes for one dictionary and exact language.
use kyubi_engine_api as api;
use sha2::{Digest as _, Sha256};
use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Contents {
    decisions: Vec<api::SiteWordingDecision>,
    /// Dictionary-wide registrations, stored separately from each tag's wording decisions.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    registrations: std::collections::BTreeMap<String, api::WordingAcceptance>,
}

pub(crate) struct SiteLanguage {
    path: PathBuf,
    contents: Contents,
    limit: NonZeroUsize,
    file_digest: [u8; 32],
    pub(crate) revision: api::Digest,
}

impl SiteLanguage {
    pub(crate) fn load(
        state_dir: &Path,
        dictionary: &str,
        language: &str,
        base: api::Digest,
        limit: NonZeroUsize,
    ) -> Result<Self, api::Error> {
        let scope =
            serde_json::to_vec(&(dictionary, language)).map_err(|_| api::Error::Unavailable)?;
        let name = kyubi_fs::hex::encode(&Sha256::digest(&scope));
        let path = state_dir
            .join("language-decisions")
            .join(format!("{name}.toml"));
        let (bytes, contents) = match kyubi_fs::read_bounded(&path, limit) {
            Ok(bytes) => {
                let contents = toml::from_str(
                    std::str::from_utf8(&bytes).map_err(|_| api::Error::Unavailable)?,
                )
                .map_err(|_| api::Error::Unavailable)?;
                (bytes, contents)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), Contents::default()),
            Err(_) => return Err(api::Error::Unavailable),
        };
        let mut hash = Sha256::new();
        hash.update(base.0.as_bytes());
        hash.update(Sha256::digest(&scope));
        let file_digest = Sha256::digest(&bytes).into();
        hash.update(bytes);
        let revision = api::Digest(kyubi_core::Hash32::from_bytes(hash.finalize().into()));
        Ok(Self {
            path,
            contents,
            limit,
            file_digest,
            revision,
        })
    }
    pub(crate) fn decisions(&self) -> &[api::SiteWordingDecision] {
        &self.contents.decisions
    }

    pub(crate) fn append(mut self, change: api::SiteWordingDecision) -> Result<(), api::Error> {
        self.contents.decisions.push(change);
        self.save()
    }

    pub(crate) fn registered(&self) -> impl Iterator<Item = &str> {
        self.contents.registrations.keys().map(String::as_str)
    }

    pub(crate) fn register(
        mut self,
        language: String,
        signed: api::WordingAcceptance,
    ) -> Result<(), api::Error> {
        if self
            .contents
            .registrations
            .insert(language, signed)
            .is_some()
        {
            return Err(api::Error::Conflict);
        }
        self.save()
    }

    fn save(self) -> Result<(), api::Error> {
        let text = toml::to_string(&self.contents).map_err(|_| api::Error::Unavailable)?;
        if text.len() > self.limit.get() {
            return Err(api::Error::Budget);
        }
        let parent = self.path.parent().ok_or(api::Error::Unavailable)?;
        std::fs::create_dir_all(parent).map_err(|_| api::Error::Unavailable)?;
        let _lease = kyubi_fs::FileLease::acquire(&self.path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::WouldBlock {
                api::Error::TryLater
            } else {
                api::Error::Unavailable
            }
        })?;
        let current = match kyubi_fs::read_bounded(&self.path, self.limit) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(_) => return Err(api::Error::Unavailable),
        };
        if <[u8; 32]>::from(Sha256::digest(current)) != self.file_digest {
            return Err(api::Error::Conflict);
        }
        kyubi_fs::save(&self.path, text.as_bytes()).map_err(|_| api::Error::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn registering_a_tag_survives_restart_and_rejects_stale_or_duplicate_registration() {
        let root = tempfile::tempdir().unwrap();
        let limit = NonZeroUsize::new(8192).unwrap();
        let base = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
        let catalog = || SiteLanguage::load(root.path(), "plant", "", base, limit).unwrap();
        let signed = api::WordingAcceptance {
            by: "translator".into(),
            at_ms: 27,
        };
        let stale = catalog();
        catalog().register("de-CH".into(), signed.clone()).unwrap();
        assert!(matches!(
            stale.register("pt-BR".into(), signed.clone()),
            Err(api::Error::Conflict)
        ));
        assert!(matches!(
            catalog().register("de-CH".into(), signed.clone()),
            Err(api::Error::Conflict)
        ));
        catalog().register("pt-BR".into(), signed).unwrap();
        assert_eq!(
            catalog().registered().collect::<Vec<_>>(),
            ["de-CH", "pt-BR"]
        );
    }

    #[test]
    fn restart_recovers_the_signed_change_only_for_its_dictionary_and_tag() {
        let root = tempfile::tempdir().unwrap();
        let base = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
        let load = |dictionary, tag| {
            SiteLanguage::load(
                root.path(),
                dictionary,
                tag,
                base,
                NonZeroUsize::new(8192).unwrap(),
            )
            .unwrap()
        };
        let site = load("plant", "de");
        let original = site.revision;
        let change = api::SiteWordingDecision {
            language: "de".into(),
            refused: false,
            signed: api::WordingAcceptance {
                by: "operator".into(),
                at_ms: 17,
            },
            rows: vec![api::ResolvedWording {
                id: std::num::NonZeroU32::MIN,
                wording: api::LanguageWording {
                    group: api::LanguageTermGroup::Unit,
                    label: "Stunde".into(),
                    synonyms: vec![],
                    back: None,
                    base: false,
                    provenance: vec![],
                },
            }],
        };
        let concurrent = load("plant", "de");
        site.append(change.clone()).unwrap();
        assert!(matches!(
            concurrent.append(change.clone()),
            Err(api::Error::Conflict)
        ));
        let reopened = load("plant", "de");
        assert_ne!(reopened.revision, original);
        assert_eq!(reopened.decisions(), &[change]);
        assert!(load("plant", "de-CH").decisions().is_empty());
        assert!(load("other", "de").decisions().is_empty());
    }
}
