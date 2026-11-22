//! The first run's "Choose what to connect": the packages that came with the program (the
//! catalogue beside it, `adapters/catalog.toml`, each pinned by digest), shown as their cards,
//! some ticked for this box's install profile (`suggested_for` in each card, data); only the
//! ticked ones are installed, through the same pinned, reviewed install as every package. No
//! package list is in this code.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use kyubi_adapter_contract::adapter::ResourceKind;
use kyubi_front_door::{Outcome, PluginCard, PluginResult, Plugins};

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
    /// One install at a time, whether the first run or Settings asked for it.
    one_install: std::sync::Mutex<()>,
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
            one_install: std::sync::Mutex::new(()),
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
            one_install: std::sync::Mutex::new(()),
        }
    }

    /// The one store of installed packages the set-up and Settings read too.
    fn repository(&self) -> Result<kyubi_config::packages::DirectoryPackages, String> {
        kyubi_collector::adapter_settings::repository(&self.config).map_err(|e| format!("{e:#}"))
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
                let (icon, tags, title, description) = card.map_or_else(
                    || (Vec::new(), Vec::new(), String::new(), String::new()),
                    |c| {
                        (
                            c.presentation.icon,
                            c.presentation.tags,
                            c.title,
                            c.description,
                        )
                    },
                );
                Some(PluginCard {
                    id: manifest.id.clone(),
                    title,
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

    fn install(&self, ids: &[String], each: &mut dyn FnMut(PluginResult)) {
        // A poisoned lock only means an earlier install panicked: this one still runs alone.
        let _one = self
            .one_install
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = |id: &str, result: Outcome, reason: Option<String>| PluginResult {
            id: id.to_owned(),
            result,
            reason,
        };
        // Only what is offered, once each; one already installed is not installed again.
        let offered = match self.offer() {
            Ok(offered) => offered,
            Err(e) => {
                for id in ids {
                    each(result(
                        id,
                        Outcome::Failed,
                        Some(format!(
                            "the packages that came with the program cannot be read: {e}"
                        )),
                    ));
                }
                return;
            }
        };
        let mut new = Vec::new();
        let mut seen = BTreeSet::new();
        for id in ids {
            match offered.iter().find(|o| &o.id == id) {
                _ if !seen.insert(id.clone()) => {
                    each(result(id, Outcome::Refused, Some("chosen twice".into())));
                }
                None => each(result(
                    id,
                    Outcome::Refused,
                    Some("not one of the packages offered".into()),
                )),
                Some(card) if card.installed => each(result(id, Outcome::AlreadyInstalled, None)),
                Some(_) => new.push(id.clone()),
            }
        }
        if new.is_empty() {
            return;
        }
        let mut answered = BTreeSet::new();
        let ran = self.repository().and_then(|mut repository| {
            let into = repository.root().display().to_string();
            tracing::info!(
                packages = new.len(),
                repository = %into,
                catalogue = %self.catalog.display(),
                "installing packages that came with the program"
            );
            repository.install_bundled_each(&self.catalog, &new, &mut |id, installed| {
                answered.insert(id.to_owned());
                match installed {
                    Ok(_) => {
                        tracing::info!(package = id, repository = %into, "package installed");
                        each(result(id, Outcome::Installed, None));
                    }
                    Err(e) => {
                        tracing::warn!(package = id, repository = %into, "package not installed: {e}");
                        each(result(id, Outcome::Failed, Some(e)));
                    }
                }
            })
        });
        if let Err(e) = ran {
            tracing::warn!("the chosen packages were not installed: {e}");
            for id in new.iter().filter(|id| !answered.contains(*id)) {
                each(result(id, Outcome::Failed, Some(e.clone())));
            }
        }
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
        distribution_of(dir, &["fixture-reader"])
    }

    /// A distribution folder with one native (program file) package per id, each with its card,
    /// all pinned in one catalogue.
    fn distribution_of(dir: &Path, ids: &[&str]) -> PathBuf {
        let adapters = dir.join("adapters");
        std::fs::create_dir_all(&adapters).unwrap();
        let mut catalog_text = String::from("version = 1\n");
        for id in ids {
            let digest = native_package(dir, &adapters, id);
            catalog_text.push_str(&format!(
                "\n[[packages]]\ndirectory = \"{id}\"\ndigest = \"{digest}\"\n"
            ));
        }
        let catalog = adapters.join("catalog.toml");
        std::fs::write(&catalog, catalog_text).unwrap();
        catalog
    }

    /// One native package `id` in `adapters`; its pin.
    fn native_package(dir: &Path, adapters: &Path, id: &str) -> String {
        use kyubi_adapter_contract::{adapter::*, connection_setup::*};
        let artifact = dir.join(format!("{id}.bin"));
        std::fs::write(&artifact, format!("{id}: metadata fixture, never executed")).unwrap();
        let candidate = adapters.join(id);
        kyubi_config::packages::qualification::native_candidate_with_data(
            &candidate,
            &artifact,
            |path, sha256, bytes| {
                let setup = SetupAdapter {
                    id: id.to_owned(),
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
        kyubi_fs::hex::encode(&sha2::Sha256::digest(
            std::fs::read(candidate.join("adapter.toml")).unwrap(),
        ))
    }

    /// Every result `install` gives, in order.
    fn results(bundled: &Bundled, ids: &[&str]) -> Vec<PluginResult> {
        let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
        let mut out = Vec::new();
        bundled.install(&ids, &mut |r| out.push(r));
        out
    }

    fn outcomes(results: &[PluginResult]) -> Vec<(&str, Outcome)> {
        results.iter().map(|r| (r.id.as_str(), r.result)).collect()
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
        // Not offered: refused with its reason; the offered one is still installed.
        let first = results(&bundled, &["other", "fixture-reader"]);
        assert_eq!(
            outcomes(&first),
            [
                ("other", Outcome::Refused),
                ("fixture-reader", Outcome::Installed)
            ]
        );
        assert_eq!(
            first[0].reason.as_deref(),
            Some("not one of the packages offered")
        );
        let after = bundled.offer().unwrap();
        assert!(after[0].installed && after[0].ticked);
        // Already installed: not installed again.
        assert_eq!(
            outcomes(&results(&bundled, &["fixture-reader"])),
            [("fixture-reader", Outcome::AlreadyInstalled)]
        );
        assert_eq!(
            kyubi_collector::adapter_settings::all_installed(&config)
                .unwrap()
                .len(),
            1
        );
        // One store: the one the set-up reads, in the configured state (data) folder.
        let store = kyubi_collector::adapter_settings::repository(&config).unwrap();
        assert_eq!(bundled.repository().unwrap().root(), store.root());
        assert!(store.root().starts_with(dir.path().join("state")));
        assert!(store.root().is_dir());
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
            assert!(!offer.title.is_empty(), "{} has no title", card.display());
            for profile in &offer.suggested_for {
                assert!(known.contains_key(profile), "{}: {profile}", card.display());
            }
            ticked += usize::from(!offer.suggested_for.is_empty());
        }
        // A few, not all.
        assert!((1..=4).contains(&ticked), "{ticked}");
    }

    /// The reviewer's choice on the Windows installer: five packages, the program-file (native)
    /// kind among them, plus one that is not offered; every one gets a result and the five are
    /// installed, one by one, through the same pinned path.
    #[test]
    fn five_bundled_native_packages_are_installed_one_by_one_each_with_its_result() {
        let dir = tempfile::tempdir().unwrap();
        let five = [
            "kyubi-mqtt-sparkplug",
            "kyubi-opcua-native",
            "native-timescaledb",
            "native-postgres",
            "native-http-json",
        ];
        let catalog = distribution_of(dir.path(), &five);
        let config = config(dir.path());
        let bundled = Bundled::at(
            &config,
            catalog,
            Some("edge-screen".into()),
            limits(),
            NonZeroUsize::new(120).unwrap(),
        );
        let mut chosen = five.to_vec();
        chosen.insert(2, "not-shipped");
        let got = results(&bundled, &chosen);
        assert_eq!(got.len(), 6, "one result each: {got:?}");
        for r in &got {
            if r.id == "not-shipped" {
                assert_eq!(r.result, Outcome::Refused);
                assert!(r.reason.is_some());
            } else {
                assert_eq!(r.result, Outcome::Installed, "{r:?}");
            }
        }
        let installed = kyubi_collector::adapter_settings::all_installed(&config).unwrap();
        assert_eq!(installed.len(), 5);
        assert!(bundled.offer().unwrap().iter().all(|c| c.installed));
    }
}
