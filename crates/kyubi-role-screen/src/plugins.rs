//! The first run's "Choose what to connect": the packages that came with the program (the
//! catalogue beside it, `adapters/catalog.toml`, each pinned by digest), shown as their cards,
//! some ticked for this box's install profile (`suggested_for` in each card, data); only the
//! ticked ones are installed, through the same pinned, reviewed install as every package. No
//! package list is in this code.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use kyubi_adapter_contract::adapter::ResourceKind;
use kyubi_front_door::{PluginCard, Plugins};

use crate::presentation;

/// The packages beside the program, offered to and installed for one configuration.
pub(crate) struct Bundled {
    config: PathBuf,
    /// The catalogue: `adapters/catalog.toml` beside the program.
    catalog: PathBuf,
    /// The install profile the installer chose (`install.toml` beside the program), if any.
    profile: Option<String>,
    limits: presentation::Limits,
    description_chars: NonZeroUsize,
}

/// The program's own folder: the real file, not a link to it.
fn program_folder() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    std::fs::canonicalize(&exe)
        .unwrap_or(exe)
        .parent()
        .map(Path::to_path_buf)
}

/// `[install] profile` of `install.toml` in `folder` (the installers write it).
fn installed_profile(folder: &Path) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct File {
        install: Install,
    }
    #[derive(serde::Deserialize)]
    struct Install {
        profile: String,
    }
    let bytes =
        kyubi_fs::read_bounded(&folder.join("install.toml"), NonZeroUsize::new(4096)?).ok()?;
    let file: File = toml::from_str(std::str::from_utf8(&bytes).ok()?).ok()?;
    Some(file.install.profile)
}

/// What a package connects, as the first run groups it; none for what it does not offer.
fn group(resources: &ResourceKind) -> Option<&'static str> {
    match resources {
        ResourceKind::Signals => Some("plant"),
        ResourceKind::Business => Some("business"),
        ResourceKind::Sink => Some("out"),
        ResourceKind::Names | ResourceKind::Write | ResourceKind::Intake | ResourceKind::Scan => {
            None
        }
    }
}

impl Bundled {
    /// The packages beside the running program; none offered when it has no catalogue.
    pub(crate) fn beside_program(
        config: &Path,
        limits: presentation::Limits,
        description_chars: NonZeroUsize,
    ) -> Option<Self> {
        let folder = program_folder()?;
        let catalog = folder.join(kyubi_config::packages::DISTRIBUTION_CATALOG);
        catalog.is_file().then(|| Self {
            config: config.to_path_buf(),
            catalog,
            profile: installed_profile(&folder),
            limits,
            description_chars,
        })
    }

    #[cfg(test)]
    pub(crate) fn at(
        config: &Path,
        catalog: PathBuf,
        profile: Option<String>,
        limits: presentation::Limits,
        description_chars: NonZeroUsize,
    ) -> Self {
        Self {
            config: config.to_path_buf(),
            catalog,
            profile,
            limits,
            description_chars,
        }
    }

    fn repository(&self) -> Result<kyubi_config::packages::DirectoryPackages, String> {
        let policy =
            kyubi_collector::settings::effective(&self.config).map_err(|e| format!("{e:#}"))?;
        kyubi_config::packages::DirectoryPackages::in_state(
            &kyubi_collector::state::dir(&self.config),
            policy.packages,
        )
    }
}

impl Plugins for Bundled {
    fn offer(&self) -> Result<Vec<PluginCard>, String> {
        let repository = self.repository()?;
        let installed: BTreeSet<String> = repository
            .artifacts()?
            .into_iter()
            .map(|(p, _)| p.manifest.id)
            .collect();
        let bundled = repository.bundled(&self.catalog).inspect_err(|e| {
            tracing::warn!("the packages that came with the program cannot be offered: {e}");
        })?;
        Ok(bundled
            .into_iter()
            .filter_map(|b| {
                let manifest = &b.package.manifest;
                let group = group(&manifest.resources)?;
                let card = presentation::offer_in_folder(
                    &b.package,
                    &b.folder,
                    self.limits,
                    self.description_chars,
                );
                let suggested = card.as_ref().is_some_and(|c| {
                    self.profile
                        .as_ref()
                        .is_some_and(|p| c.suggested_for.iter().any(|s| s == p))
                });
                let is_installed = installed.contains(&manifest.id);
                let (icon, tags, description) = card.map_or_else(
                    || (Vec::new(), Vec::new(), String::new()),
                    |c| (c.presentation.icon, c.presentation.tags, c.description),
                );
                Some(PluginCard {
                    id: manifest.id.clone(),
                    version: manifest.version.clone(),
                    group: group.to_owned(),
                    description,
                    icon,
                    tags,
                    ticked: suggested || is_installed,
                    installed: is_installed,
                })
            })
            .collect())
    }

    fn install(&self, ids: &[String]) -> Result<Vec<String>, String> {
        // Only what is offered; one already installed is not installed again.
        let offered = self.offer()?;
        let chosen: BTreeSet<String> = ids.iter().cloned().collect();
        if chosen.len() != ids.len() || !chosen.iter().all(|id| offered.iter().any(|o| &o.id == id))
        {
            return Err("a chosen package is not offered".into());
        }
        let new: BTreeSet<String> = offered
            .iter()
            .filter(|o| chosen.contains(&o.id) && !o.installed)
            .map(|o| o.id.clone())
            .collect();
        if new.is_empty() {
            return Ok(Vec::new());
        }
        let installed = self
            .repository()?
            .install_bundled_chosen(&self.catalog, &new)
            .inspect_err(|e| tracing::warn!("the chosen packages were not installed: {e}"))?;
        tracing::info!(packages = ?new, "installed in the first run");
        Ok(installed.into_iter().map(|p| p.manifest.id).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest as _;

    const CARD: &str = "icon = [\"M2 2h4\"]\ntags = [\"Plant\", \"Fixture\"]\ndescription = \"Reads nothing; a fixture.\"\nsuggested_for = [\"edge-screen\"]\n";

    fn limits() -> presentation::Limits {
        let n = |v: usize| NonZeroUsize::new(v).unwrap();
        presentation::Limits {
            bytes: n(4096),
            paths: n(8),
            path_bytes: n(1024),
            tags: n(6),
            tag_chars: n(24),
        }
    }

    /// A distribution folder beside a program: one reader package with its card, pinned.
    fn distribution(dir: &Path) -> PathBuf {
        use kyubi_adapter_contract::{adapter::*, connection_setup::*};
        let adapters = dir.join("adapters");
        std::fs::create_dir_all(&adapters).unwrap();
        let artifact = dir.join("reader.bin");
        std::fs::write(&artifact, b"metadata fixture, never executed").unwrap();
        let candidate = adapters.join("fixture-reader");
        kyubi_config::packages::qualification::native_candidate_with_data(
            &candidate,
            &artifact,
            |path, sha256, bytes| {
                let setup = SetupAdapter {
                    id: "fixture-reader".into(),
                    label: "Fixture reader".into(),
                    description: "Reads nothing".into(),
                    device_identity: vec![kyubi_adapter_contract::device_identity::Part {
                        field: "host".into(),
                        kind: kyubi_adapter_contract::device_identity::Kind::NetworkHost,
                        first_before: None,
                    }],
                    actions: vec![],
                    fields: vec![SetupField {
                        draft: None,
                        id: "host".into(),
                        label: "host".into(),
                        help: String::new(),
                        required: true,
                        max_bytes: 64.try_into().unwrap(),
                        kind: SetupValueKind::Text,
                        default: Some("127.0.0.1".into()),
                        apply: None,
                    }],
                };
                let mut manifest = AdapterManifest::native(
                    setup,
                    PackageFile {
                        path,
                        sha256,
                        bytes,
                    },
                    "1.0.0",
                    "source-v3",
                    ResourceKind::Signals,
                )
                .unwrap();
                manifest.protocols = vec!["fixture".into()];
                manifest.capabilities = vec![
                    ReadCapability::Read,
                    ReadCapability::Browse,
                    ReadCapability::Setup,
                ];
                manifest.performance = Some(
                    serde_json::from_str(include_str!("../../../testdata/source-rating.json"))
                        .unwrap(),
                );
                Ok(manifest)
            },
            &[(presentation::KEY, CARD)],
        )
        .unwrap();
        let digest: String =
            sha2::Sha256::digest(std::fs::read(candidate.join("adapter.toml")).unwrap())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
        let catalog = adapters.join("catalog.toml");
        std::fs::write(
            &catalog,
            format!("version = 1\n\n[[packages]]\ndirectory = \"fixture-reader\"\ndigest = \"{digest}\"\n"),
        )
        .unwrap();
        catalog
    }

    fn config(dir: &Path) -> PathBuf {
        let path = dir.join("channels.toml");
        std::fs::write(
            &path,
            format!(
                "[edge]\nid='edge-test'\nstate_dir={:?}\nlog_dir={:?}\n",
                dir.join("state").display().to_string(),
                dir.join("log").display().to_string()
            ),
        )
        .unwrap();
        path
    }

    #[test]
    fn the_cards_are_offered_ticked_for_the_role_and_only_the_chosen_are_installed() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = distribution(dir.path());
        let config = config(dir.path());
        let chars = NonZeroUsize::new(120).unwrap();
        let other = Bundled::at(
            &config,
            catalog.clone(),
            Some("edge".into()),
            limits(),
            chars,
        );
        let offered = other.offer().unwrap();
        assert_eq!(offered.len(), 1);
        let card = &offered[0];
        assert_eq!(
            (
                card.id.as_str(),
                card.group.as_str(),
                card.description.as_str()
            ),
            ("fixture-reader", "plant", "Reads nothing; a fixture.")
        );
        assert_eq!(card.tags, ["Plant", "Fixture"]);
        // Not suggested for this profile, not installed.
        assert!(!card.ticked && !card.installed);
        let bundled = Bundled::at(
            &config,
            catalog,
            Some("edge-screen".into()),
            limits(),
            chars,
        );
        assert!(bundled.offer().unwrap()[0].ticked);
        // Not offered: refused, nothing installed.
        assert!(
            bundled
                .install(&["fixture-reader".into(), "other".into()])
                .is_err()
        );
        assert!(
            kyubi_collector::adapter_settings::all_installed(&config)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            bundled.install(&["fixture-reader".into()]).unwrap(),
            ["fixture-reader"]
        );
        let after = bundled.offer().unwrap();
        assert!(after[0].installed && after[0].ticked);
        // Already installed: not installed again.
        assert!(
            bundled
                .install(&["fixture-reader".into()])
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            kyubi_collector::adapter_settings::all_installed(&config)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn an_unsafe_description_drops_the_card_not_the_package() {
        let n = NonZeroUsize::new(10).unwrap();
        assert!(presentation::offer(CARD, limits(), n).is_err());
        let control = "description = \"two\\nlines\"\n";
        assert!(presentation::offer(control, limits(), NonZeroUsize::new(120).unwrap()).is_err());
        let profile = "suggested_for = [\"Edge Screen\"]\n";
        assert!(presentation::offer(profile, limits(), NonZeroUsize::new(120).unwrap()).is_err());
    }

    #[test]
    fn every_shipped_card_names_real_profiles_and_a_short_description() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let profiles: toml::Table = toml::from_str(
            &std::fs::read_to_string(root.join("crates/kyubi-bin/profiles.toml")).unwrap(),
        )
        .unwrap();
        let known = profiles["profiles"].as_table().unwrap();
        let mut ticked = 0;
        for entry in std::fs::read_dir(root.join("connectors")).unwrap() {
            let card = entry.unwrap().path().join("card.toml");
            let Ok(text) = std::fs::read_to_string(&card) else {
                continue;
            };
            let offer = presentation::offer(&text, limits(), NonZeroUsize::new(120).unwrap())
                .unwrap_or_else(|why| panic!("{}: {why}", card.display()));
            assert!(!offer.description.is_empty(), "{}", card.display());
            for profile in &offer.suggested_for {
                assert!(known.contains_key(profile), "{}: {profile}", card.display());
            }
            ticked += usize::from(!offer.suggested_for.is_empty());
        }
        // A few, not all.
        assert!((1..=4).contains(&ticked), "{ticked}");
    }
}
