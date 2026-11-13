//! Only the gateway can reach a write package: the collector's source admission
//! and the destination host both refuse an installed write package.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::adapter::{PackageFile, ResourceKind};
use kyubi_core::adapter_sink::DeliveryPolicy;
use kyubi_core::installed_sources::InstalledSources;

fn setup() -> kyubi_core::connection_setup::SetupAdapter {
    toml::from_str(
        "id = 'reach-check'\nlabel = 'Reachability fixture'\ndescription = 'Write manifest only'\nactions = []\n[[fields]]\nid = 'endpoint'\nlabel = 'Endpoint'\nhelp = 'Unused'\nrequired = true\nmax_bytes = 64\ndefault = '127.0.0.1:0'\n",
    )
    .unwrap()
}
fn installed(root: &std::path::Path) -> kyubi_config::packages::qualification::InstalledFixture {
    // Any reviewed bytes will do: neither host may launch it, so it never runs.
    kyubi_config::packages::qualification::install_native(
        root,
        &std::env::current_exe().unwrap(),
        |path, sha256, bytes| {
            kyubi_write_process::package::manifest(
                PackageFile {
                    path,
                    sha256,
                    bytes,
                },
                "1.0",
                setup(),
                "reach-space".into(),
                Default::default(),
            )
        },
    )
    .unwrap()
}

#[test]
fn collector_and_destination_hosts_cannot_open_a_write_package() {
    let root = tempfile::tempdir().unwrap();
    let fixture = installed(root.path());
    assert_eq!(fixture.package.manifest.resources, ResourceKind::Write);
    let policy = kyubi_config::bootstrap_policy().unwrap();
    // Collector: neither as a write connection nor relabelled as a signal source.
    for resource in ["write", "signals"] {
        let desired: InstalledSources = serde_json::from_value(serde_json::json!({
            "runtime": [],
            "source": [{
                "resource": resource, "id": "reach-device", "adapter": "reach-check",
                "version": "1.0", "digest": fixture.package.digest, "runtime": null,
                "enabled": true,
                "settings": {"adapter": "reach-check", "values": {"endpoint": "127.0.0.1:1"}},
                "channels": [],
                "policy": toml::from_str::<toml::Value>(include_str!("../../../config/source-process-defaults.toml")).unwrap(),
            }],
            "submitted": "",
        }))
        .unwrap();
        let refused = kyubi_integration::sources::validate(
            &desired,
            std::slice::from_ref(&fixture.package),
            policy.admission,
        )
        .unwrap_err();
        assert!(!refused.is_empty(), "{resource}");
    }
    // Destination host: a write package is not a delivery package.
    let ceiling: DeliveryPolicy =
        toml::from_str(include_str!("../../../config/sink-process-defaults.toml")).unwrap();
    let host = kyubi_sink_process::Host::new(
        kyubi_sink_process::Configuration {
            package: fixture.package.clone(),
            process: kyubi_process::ProcessSpec {
                executable: fixture.artifact.clone(),
                arguments: vec![],
                environment: Default::default(),
            },
            policy: ceiling.clone(),
            settings: kyubi_core::connection_setup::SetupDraft {
                adapter: "reach-check".into(),
                values: [("endpoint".into(), "127.0.0.1:1".into())].into(),
            },
            mappings: vec![],
            credentials: Default::default(),
        },
        &ceiling,
        std::sync::Arc::new(kyubi_process::Admission::new(std::num::NonZeroUsize::MIN).unwrap()),
    );
    assert!(host.is_err());
}

#[tokio::test]
async fn a_package_that_is_not_a_write_package_cannot_be_approved_for_writing() {
    let root = tempfile::tempdir().unwrap();
    let fixture = kyubi_config::packages::qualification::install_native(
        root.path(),
        &std::env::current_exe().unwrap(),
        |path, sha256, bytes| {
            let mut manifest = kyubi_core::adapter::AdapterManifest::native(
                setup(),
                PackageFile {
                    path,
                    sha256,
                    bytes,
                },
                "1.0",
                "business-v1",
                ResourceKind::Business,
            )?;
            manifest.capabilities = vec![kyubi_core::adapter::ReadCapability::BusinessPages];
            manifest.protocols = vec!["reach-space".into()];
            Ok(manifest)
        },
    )
    .unwrap();
    let artifacts = vec![(fixture.package.clone(), fixture.artifact.clone())];
    let approval = kyubi_gateway::package::Approval {
        package: "reach-check".into(),
        digest: fixture.package.digest.clone(),
    };
    let refused = kyubi_gateway::package::Writer::resolve(
        &artifacts,
        &approval,
        kyubi_gateway::layout::Layout::shipped()
            .unwrap()
            .package_bounds(),
        &kyubi_process::Admission::new(std::num::NonZeroUsize::MIN).unwrap(),
    )
    .await
    .err()
    .unwrap();
    assert!(refused.contains("not a write package"), "{refused}");
}
