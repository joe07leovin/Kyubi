//! Retained package inventory and explicit collection choices. No adapter syntax
//! or runtime is interpreted here; exact wire options survive deselection.
use super::Collection;
use anyhow::{Result, ensure};
use kyubi_adapter_contract::{adapter_source::WireChannel, installed_sources::InstalledSources};
use kyubi_context::mapping_workspace::SignalKey;
use kyubi_core::DeviceId;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
};

impl Collection {
    /// Validate the complete inventory independently of delivery selection limits.
    /// Address-only workspace keys must be unambiguous across representations.
    pub fn package_catalog(
        &self,
        capacity: NonZeroUsize,
    ) -> Result<BTreeMap<String, Vec<WireChannel>>> {
        let Some(installed) = &self.installed else {
            ensure!(
                self.source_catalog.is_empty(),
                "Package catalogue has no source definitions"
            );
            return Ok(BTreeMap::new());
        };
        ensure!(
            self.source_catalog
                .keys()
                .all(|id| installed.connections.iter().any(|source| &source.id == id)),
            "Package catalogue references an unavailable connection"
        );
        let mut total = 0_usize; // Snapshot count, bounded before projecting any entries.
        let mut catalog = BTreeMap::new();
        for source in &installed.connections {
            let device = DeviceId::new(&source.id)?;
            let entries = self.source_catalog.get(&source.id).ok_or_else(|| {
                anyhow::anyhow!("Package source is missing its retained catalogue")
            })?;
            total = total
                .checked_add(entries.len())
                .filter(|n| *n <= capacity.get())
                .ok_or_else(|| {
                    anyhow::anyhow!("Package catalogue exceeds admission.max_capacity")
                })?;
            let mut addresses = BTreeMap::new();
            for entry in entries {
                entry.source_channel(&device)?;
                ensure!(
                    addresses.insert(entry.address.as_str(), entry).is_none(),
                    "Package catalogue has duplicate or ambiguous addresses"
                );
            }
            ensure!(
                source
                    .channels
                    .iter()
                    .all(
                        |channel| addresses.get(channel.address.as_str()).copied() == Some(channel)
                    ),
                "Selected channel differs from retained catalogue; review the exact channel options"
            );
            catalog.insert(source.id.clone(), entries.clone());
        }
        Ok(catalog)
    }

    /// Apply workspace selection without changing connection ownership or options.
    /// A disabled connection keeps its configured selection; selecting it requires
    /// the existing reviewed connection action, never an implicit enable.
    pub fn select_package_channels(&mut self, selected: &BTreeSet<SignalKey>) -> Result<()> {
        let Some(mut installed) = self.installed.clone() else {
            return Ok(());
        };
        let catalog = &self.source_catalog;
        for source in &mut installed.connections {
            let entries = catalog.get(&source.id).ok_or_else(|| {
                anyhow::anyhow!("Package source is missing its retained catalogue")
            })?;
            let device = DeviceId::new(&source.id)?;
            let addresses: BTreeSet<_> =
                entries.iter().map(|entry| entry.address.as_str()).collect();
            ensure!(
                selected
                    .iter()
                    .filter(|key| key.device == device)
                    .all(|key| addresses.contains(key.address.as_str())),
                "Selected address is absent from the retained catalogue"
            );
            if !source.enabled {
                ensure!(
                    !selected.iter().any(|key| key.device == device),
                    "Connection is disabled; enable it through the reviewed connection action first"
                );
                continue;
            }
            let mut channels = Vec::new();
            let mut retained = BTreeSet::new();
            // Metadata-only edits must not reorder the running source's exact
            // selection and manufacture a worker restart.
            for entry in &source.channels {
                let key = SignalKey {
                    device: device.clone(),
                    address: kyubi_core::ChannelAddress::new(&entry.address)?,
                };
                if selected.contains(&key) {
                    channels.push(entry.clone());
                    retained.insert(entry.address.as_str());
                }
            }
            for entry in entries.iter() {
                let key = SignalKey {
                    device: device.clone(),
                    address: kyubi_core::ChannelAddress::new(&entry.address)?,
                };
                if selected.contains(&key) && !retained.contains(entry.address.as_str()) {
                    channels.push(entry.clone());
                }
            }
            ensure!(
                channels.len() <= source.policy.channels.get(),
                "Collection selection exceeds this connection's declared channel budget"
            );
            source.channels = channels;
        }
        self.installed = Some(installed);
        Ok(())
    }

    /// A separately reviewed connection edit supersedes selected channel options.
    /// Inventory from another package/version/pin or source settings revision
    /// cannot be silently reassigned.
    pub fn replace_package_sources(&mut self, desired: InstalledSources) {
        self.source_catalog
            .retain(|id, _| desired.connections.iter().any(|source| &source.id == id));
        for source in &desired.connections {
            let same_owner = self
                .installed
                .as_ref()
                .and_then(|old| old.connections.iter().find(|old| old.id == source.id))
                .is_some_and(|old| {
                    old.adapter == source.adapter
                        && old.version == source.version
                        && old.digest == source.digest
                        && old.settings == source.settings
                });
            let entries = self.source_catalog.entry(source.id.clone()).or_default();
            if !same_owner {
                entries.clear();
            }
            for channel in &source.channels {
                if let Some(old) = entries
                    .iter_mut()
                    .find(|old| old.address == channel.address)
                {
                    *old = channel.clone();
                } else {
                    entries.push(channel.clone());
                }
            }
        }
        self.installed = Some(desired);
    }
}

/// A collection with one installed package, in a temporary folder, for tests.
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::unwrap_used)]
pub fn fixture() -> (tempfile::TempDir, std::path::PathBuf, Collection) {
    use kyubi_adapter_contract::{
        adapter_source::WireProtocol,
        connection_setup::SetupDraft,
        installed_sources::{InstalledConnection, SourcePolicy},
    };
    let temporary = tempfile::tempdir().unwrap();
    let config = temporary.path().join("channels.toml");
    let mut policy: SourcePolicy =
        kyubi_config::input::parse_toml(kyubi_config::installed_sources::DEFAULTS).unwrap();
    policy.channels = NonZeroUsize::new(1).unwrap();
    let channel = |address: &str| WireChannel {
        protocol: WireProtocol {
            namespace: "fixture".into(),
        },
        address: address.into(),
        encoding: "u64be".into(),
        settings: [("opaque-option".into(), format!("option-for-{address}"))].into(),
    };
    let source = InstalledConnection {
        resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
        id: "package-source".into(),
        adapter: "catalogue-fixture".into(),
        version: "1.0.0".into(),
        digest: "ab".repeat(32),
        runtime: None,
        enabled: true,
        settings: SetupDraft {
            adapter: "catalogue-fixture".into(),
            values: BTreeMap::new(),
        },
        channels: vec![channel("opaque:a")],
        policy,
    };
    let mut disabled = source.clone();
    disabled.id = "disabled-source".into();
    disabled.enabled = false;
    let mut document: toml::Value = toml::from_str(&format!(
        "[edge]\nid='catalogue-test'\nstate_dir={:?}\nlog_dir={:?}\n",
        temporary.path().join("state"),
        temporary.path().join("raw")
    ))
    .unwrap();
    document.as_table_mut().unwrap().insert(
        "source".into(),
        toml::Value::try_from(vec![source, disabled]).unwrap(),
    );
    kyubi_fs::save(&config, toml::to_string(&document).unwrap().as_bytes()).unwrap();
    let mut collection = super::capture(&config, &crate::state::store(&config)).unwrap();
    collection
        .source_catalog
        .get_mut("package-source")
        .unwrap()
        .extend([channel("opaque:b"), channel("opaque:c")]);
    (temporary, config, collection)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn package_catalogue_preserves_options_selection_and_disabled_connections() {
        let (_temporary, config, mut collection) = fixture();
        let original = collection.installed.clone().unwrap();
        let capacity = crate::settings::effective(&config)
            .unwrap()
            .admission
            .max_capacity;
        assert_eq!(
            collection.package_catalog(capacity).unwrap()["package-source"].len(),
            3
        );
        // Inventory is larger than the declared one-channel delivery selection.
        let entries = collection.source_catalog.clone();
        collection
            .select_package_channels(&BTreeSet::new())
            .unwrap();
        assert!(
            collection.installed.as_ref().unwrap().connections[0]
                .channels
                .is_empty()
        );
        assert_eq!(
            collection.installed.as_ref().unwrap().connections[1],
            original.connections[1]
        );
        let selected = [SignalKey {
            device: DeviceId::new("package-source").unwrap(),
            address: kyubi_core::ChannelAddress::new("opaque:b").unwrap(),
        }]
        .into();
        collection.select_package_channels(&selected).unwrap();
        assert_eq!(
            collection.installed.as_ref().unwrap().connections[0].channels,
            vec![entries["package-source"][1].clone()]
        );
        assert_eq!(collection.source_catalog, entries);
        let reopened = super::super::decode(&serde_json::to_vec(&collection).unwrap()).unwrap();
        assert_eq!(reopened.source_catalog, entries);
        let active =
            super::super::validate_collection(&config, &serde_json::to_vec(&reopened).unwrap())
                .unwrap();
        assert_eq!(active.installed_channels.len(), 1);
        assert_eq!(active.mapping_catalog.unwrap().len(), 4);
        assert!(
            collection
                .package_catalog(NonZeroUsize::new(3).unwrap())
                .is_err()
        );
    }

    #[test]
    fn package_catalogue_rejects_missing_ambiguous_changed_and_unowned_entries() {
        let (_temporary, config, original) = fixture();
        let capacity = crate::settings::effective(&config)
            .unwrap()
            .admission
            .max_capacity;
        for mutation in [
            "duplicate",
            "ambiguous",
            "changed",
            "missing",
            "owner",
            "invalid",
            "missing-catalogue",
        ] {
            let mut collection = original.clone();
            let entries = collection.source_catalog.get_mut("package-source").unwrap();
            match mutation {
                "duplicate" => entries.push(entries[0].clone()),
                "ambiguous" => {
                    let mut other = entries[0].clone();
                    other.protocol.namespace = "other".into();
                    entries.push(other);
                }
                "changed" => {
                    entries[0]
                        .settings
                        .insert("opaque-option".into(), "changed".into());
                }
                "missing" => {
                    entries.remove(0);
                }
                "owner" => {
                    collection
                        .source_catalog
                        .insert("missing-source".into(), Vec::new());
                }
                "invalid" => entries[1].encoding = "unknown".into(),
                "missing-catalogue" => {
                    collection.source_catalog.remove("package-source");
                }
                _ => unreachable!(),
            }
            assert!(collection.package_catalog(capacity).is_err(), "{mutation}");
        }
        let mut collection = original.clone();
        for (device, address) in [
            ("package-source", "unknown"),
            ("disabled-source", "opaque:a"),
        ] {
            let selected = [SignalKey {
                device: DeviceId::new(device).unwrap(),
                address: kyubi_core::ChannelAddress::new(address).unwrap(),
            }]
            .into();
            assert!(collection.select_package_channels(&selected).is_err());
            assert_eq!(collection.installed, original.installed);
            assert_eq!(collection.source_catalog, original.source_catalog);
        }
    }

    #[test]
    fn package_catalogue_rebases_only_on_explicit_source_edits() {
        let (_temporary, _config, mut collection) = fixture();
        let mut desired = collection.installed.clone().unwrap();
        desired.connections[0].channels.clear();
        collection.replace_package_sources(desired.clone());
        assert_eq!(collection.source_catalog["package-source"].len(), 3);
        desired.connections[0].channels =
            vec![collection.source_catalog["package-source"][1].clone()];
        desired.connections[0].channels[0]
            .settings
            .insert("opaque-option".into(), "reviewed".into());
        collection.replace_package_sources(desired.clone());
        assert_eq!(
            collection.source_catalog["package-source"][1],
            desired.connections[0].channels[0]
        );
        desired.connections[0].digest = "cd".repeat(32);
        desired.connections.pop();
        collection.replace_package_sources(desired.clone());
        assert_eq!(collection.source_catalog.len(), 1);
        assert_eq!(
            collection.source_catalog["package-source"],
            desired.connections[0].channels
        );
    }

    #[test]
    fn package_catalogue_keeps_selection_order_and_refuses_excess_selection_atomically() {
        let (_temporary, _config, mut collection) = fixture();
        let selected: BTreeSet<_> = ["opaque:a", "opaque:b"]
            .into_iter()
            .map(|address| SignalKey {
                device: DeviceId::new("package-source").unwrap(),
                address: kyubi_core::ChannelAddress::new(address).unwrap(),
            })
            .collect();
        let before = collection.installed.clone();
        assert!(collection.select_package_channels(&selected).is_err());
        assert_eq!(collection.installed, before);
        let entries = &collection.source_catalog["package-source"];
        let source = &mut collection.installed.as_mut().unwrap().connections[0];
        source.policy.channels = NonZeroUsize::new(2).unwrap();
        source.channels = vec![entries[1].clone(), entries[0].clone()];
        let before = collection.installed.clone();
        collection.select_package_channels(&selected).unwrap();
        assert_eq!(
            collection.installed, before,
            "No selection reorder on a metadata-only save"
        );
    }
}
