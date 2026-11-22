//! Exercise the real workspace entry port, including the entry-built process host.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_adapter_contract::adapter_capabilities::{
    Browse, BrowseFactory, BrowsePage, SourceDefinition,
};
use std::sync::atomic::AtomicUsize;

pub(super) const WAIT: Duration = Duration::from_secs(15); // Disposable fixture deadlines only.
const POLL: Duration = Duration::from_millis(10);
pub(super) fn wait_until(mut condition: impl FnMut() -> bool) {
    let end = std::time::Instant::now() + WAIT;
    while !condition() {
        assert!(
            std::time::Instant::now() < end,
            "workspace fixture deadline exceeded"
        );
        std::thread::sleep(POLL);
    }
}
fn loaded(backend: &mut Backend) -> Result<WorkspaceLoad, String> {
    let mut result = None;
    wait_until(|| {
        result = backend.poll();
        result.is_some()
    });
    result.unwrap()
}

pub(super) fn installed_fixture() -> (tempfile::TempDir, PathBuf) {
    installed_fixture_mode("capabilities-browse-issues")
}
pub(super) fn installed_fixture_mode(mode: &str) -> (tempfile::TempDir, PathBuf) {
    use kyubi_adapter_contract::adapter::PackageRepository as _;
    use sha2::Digest as _;
    let (temporary, config, _) = kyubi_collector::workspace::catalog::fixture();
    let policy = kyubi_collector::settings::effective(&config).unwrap();
    let package = temporary.path().join("package");
    std::fs::create_dir(&package).unwrap();
    let artifact = include_bytes!("../../../kyubi-source-process/tests/fixtures/source.py");
    std::fs::write(package.join("source.py"), artifact).unwrap();
    let manifest = serde_json::json!({
        "format_version":1,"id":"source-fixture","version":"1.0.0","publisher":"Disposable fixture",
        "contract":"source-v3","protocols":["fixture"],"platforms":["portable"],"resources":"signals",
        "performance":serde_json::from_str::<serde_json::Value>(include_str!("../../../../testdata/source-rating.json")).unwrap(),
        "capabilities": if mode.starts_with("capabilities-events") {vec!["read","browse","history","setup","subscribe"]} else {vec!["read","browse","history","setup"]},
        "setup":{"device_identity":[{"field":"endpoint","kind":"network_host"}],"id":"source-fixture","label":"Fixture","description":"No network or device writes",
            "fields":[{"id":"endpoint","label":"Endpoint","help":"Fixture endpoint","required":true,"max_bytes":128,"kind":{"type":"text"}}],"actions":[{"id":"prepare","label":"Review fixture preparation"}]},
        "channel_setup":{"id":"source-fixture-channel","label":"Read options","description":"Fixture-owned options",
            "fields":[{"id":"read_option","label":"Read option","help":"Opaque fixture option","required":false,"max_bytes":128,"kind":{"type":"text"}}],"actions":[]},
        "entry":{"kind":"runtime","runtime":"fixture-python","artifact":"source.py","arguments":[]},
        "files":[{"path":"source.py","sha256":kyubi_core::Hash32::from_bytes(sha2::Sha256::digest(artifact).into()).to_string(),"bytes":artifact.len()}]
    });
    let manifest: kyubi_adapter_contract::adapter::AdapterManifest =
        serde_json::from_value(manifest).unwrap();
    std::fs::write(
        package.join("adapter.toml"),
        toml::to_string(&manifest).unwrap(),
    )
    .unwrap();
    let mut repository = kyubi_config::packages::DirectoryPackages::in_state(
        &kyubi_collector::state::dir(&config),
        policy.packages,
    )
    .unwrap();
    let review = repository.review(package.to_str().unwrap()).unwrap();
    let installed = repository
        .install(package.to_str().unwrap(), &review.review)
        .unwrap();
    let python = PathBuf::from(
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
            .expect("set the disposable Python fixture interpreter"),
    );
    let runtime = kyubi_adapter_contract::installed_sources::RuntimeProfile {
        id: "fixture-python".into(),
        executable: python.to_str().unwrap().into(),
        sha256: kyubi_config::installed_sources::fingerprint(
            &python,
            policy.packages.executable_bytes,
        )
        .unwrap(),
        arguments: vec![
            "-I".into(),
            "{artifact}".into(),
            mode.into(),
            "channel-options".into(),
        ],
    };
    let mut document: toml::Value =
        toml::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
    let mut sources: Vec<kyubi_adapter_contract::installed_sources::InstalledConnection> =
        document["source"].clone().try_into().unwrap();
    for source in &mut sources {
        source.adapter = installed.manifest.id.clone();
        source.version = installed.manifest.version.clone();
        source.digest = installed.digest.clone();
        source.runtime = Some(runtime.id.clone());
        source.settings.adapter = source.adapter.clone();
        source.settings.values = [("endpoint".into(), "fixture://local".into())].into();
        source.policy.channels = std::num::NonZeroUsize::new(8).unwrap();
        for channel in &mut source.channels {
            channel.settings = [("read_option".into(), "reviewed".into())].into();
        }
    }
    document["source"] = toml::Value::try_from(sources).unwrap();
    document.as_table_mut().unwrap().insert(
        "runtime".into(),
        toml::Value::try_from(vec![runtime]).unwrap(),
    );
    std::fs::write(&config, toml::to_string(&document).unwrap()).unwrap();
    (temporary, config)
}

#[test]
fn package_workspace_browse_uses_entry_host_preserves_edits_and_retains_omitted_evidence() {
    let (_temporary, config) = installed_fixture();
    // Semantic edits need an explicitly selected schema, independent of the source package.
    let schemas = config.parent().unwrap().join("review-schema");
    std::fs::create_dir(&schemas).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema/common.toml"),
        schemas.join("common.toml"),
    )
    .unwrap();
    std::fs::write(
        schemas.join("review.toml"),
        r#"id='review'
extends=['common']
[[columns]]
name='signal'
header='Reviewed name'
sheet='Signals'
position=3
order=3
width=24
description='A reviewed label supplied by a schema'
kind='Text'
allowed='None'
group='What'
example=''
always_visible=true
enabled_for=[]
required_always=false
required_for=[]
"#,
    )
    .unwrap();
    let mut document: toml::Value =
        toml::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
    document.as_table_mut().unwrap().insert(
        "context".into(),
        toml::Value::Table(toml::Table::from_iter([
            (
                "directory".into(),
                toml::Value::String(schemas.to_str().unwrap().into()),
            ),
            (
                "packs".into(),
                toml::Value::Array(vec![toml::Value::String("review".into())]),
            ),
        ])),
    );
    std::fs::write(&config, toml::to_string(&document).unwrap()).unwrap();
    let mut backend = Backend::new(&config, None).unwrap();
    assert_eq!(backend.connections().len(), 2);
    backend.browse_factory = Some(
        crate::package_factory(
            &config,
            load_for_edit(&config).unwrap().edge_id(None).unwrap(),
            backend.policy,
            Arc::new(crate::credential_tests::provider()),
        )
        .unwrap(),
    );
    let id = DeviceId::new("package-source").unwrap();
    let opening = collection_head(&config, &kyubi_collector::state::store(&config)).unwrap();
    backend.browse(&id, None).unwrap();
    let mut result = loaded(&mut backend).unwrap();
    assert_eq!(result.workspace.base().collection_digest, opening);
    assert_eq!(
        result.workspace.collection().len(),
        1,
        "Browse does not enable new channels"
    );
    assert!(
        result.notice.contains("Read access denied")
            && result.notice.contains("Discovery access denied")
    );
    assert!(
        !result
            .workspace
            .catalog()
            .iter()
            .any(|channel| channel.address.as_str() == "opaque:restricted"),
        "Omitted evidence is not a fabricated readable channel"
    );
    let key = SignalKey {
        device: id.clone(),
        address: ChannelAddress::new("s=fixture:exact").unwrap(),
    };
    assert!(!result.workspace.is_collected(&key));
    result
        .workspace
        .edit_row(
            &key,
            kyubi_context::mapping_workspace::RowField::new("signal", "Signal"),
            "engineer-name",
        )
        .unwrap();
    backend.save(&result.workspace).unwrap();
    let base = result.workspace.base().clone();
    backend.browse(&id, Some(result.workspace)).unwrap();
    let refreshed = loaded(&mut backend).unwrap();
    assert_eq!(refreshed.workspace.base(), &base);
    assert!(
        refreshed
            .workspace
            .review()
            .entries()
            .iter()
            .any(|entry| entry.row.signal == "engineer-name")
    );
    backend.save(&refreshed.workspace).unwrap();
    drop(backend);
    let mut reopened = Backend::new(&config, None).unwrap();
    let saved = reopened.resume().unwrap().unwrap();
    assert!(
        saved.notice.contains("Discovery access denied")
            && saved.notice.contains("partial discovery")
    );
    assert_eq!(reopened.browse_evidence["package-source"].omitted.len(), 2);
    assert_eq!(
        reopened.collection.source_catalog["package-source"].len(),
        2
    );
    assert!(
        mapping_bundle::current_name(&kyubi_collector::state::store(&config))
            .unwrap()
            .is_none()
    );
    assert!(
        !load_for_edit(&config).unwrap().log_dir().exists(),
        "Browse never opens the collector WAL"
    );
}

struct Controlled {
    entered: Arc<AtomicBool>,
    release: Arc<tokio::sync::Notify>,
    dropped: Arc<AtomicUsize>,
    fault: Fault,
}
#[derive(Clone, Copy)]
enum Fault {
    None,
    Representation,
    Close,
    Unsupported,
}
struct ControlledSession {
    entered: Arc<AtomicBool>,
    release: Arc<tokio::sync::Notify>,
    dropped: Arc<AtomicUsize>,
    definition: SourceDefinition,
    fault: Fault,
}
impl Drop for ControlledSession {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}
#[async_trait::async_trait]
impl BrowseFactory for Controlled {
    async fn browse(
        &self,
        definition: &SourceDefinition,
    ) -> Result<Box<dyn Browse>, kyubi_core::SourceError> {
        if matches!(self.fault, Fault::Unsupported) {
            return Err(kyubi_core::SourceError::Unsupported);
        }
        Ok(Box::new(ControlledSession {
            entered: self.entered.clone(),
            release: self.release.clone(),
            dropped: self.dropped.clone(),
            definition: definition.clone(),
            fault: self.fault,
        }))
    }
}
#[async_trait::async_trait]
impl Browse for ControlledSession {
    async fn page(&mut self, _: Option<String>) -> Result<BrowsePage, kyubi_core::SourceError> {
        self.entered.store(true, Ordering::SeqCst);
        self.release.notified().await;
        let mut wire = self.definition.connection.channels[0].clone();
        wire.settings.insert(
            "opaque-option".into(),
            "discovery default, not reviewed".into(),
        );
        if matches!(self.fault, Fault::Representation) {
            wire.encoding = "i64be".into();
        }
        let source = wire
            .source_channel(&DeviceId::new(&self.definition.connection.id).unwrap())
            .unwrap();
        let named = kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel {
            channel: wire,
            name: "source-name".into(),
            display_name: "Readable source".into(),
            path: Vec::new(),
            properties: Default::default(),
            hints: Default::default(),
        };
        Ok(BrowsePage {
            channels: vec![(source, named)],
            issues: Vec::new(),
            next: None,
            complete: false,
        })
    }
    async fn close(&mut self) -> Result<(), kyubi_core::SourceError> {
        if matches!(self.fault, Fault::Close) {
            Err(kyubi_core::SourceError::Unsupported)
        } else {
            Ok(())
        }
    }
}
fn controlled(backend: &mut Backend, fault: Fault) -> Arc<Controlled> {
    let control = Arc::new(Controlled {
        entered: Arc::new(AtomicBool::new(false)),
        release: Arc::new(tokio::sync::Notify::new()),
        dropped: Arc::new(AtomicUsize::new(0)),
        fault,
    });
    backend.browse_factory = Some(control.clone());
    control
}

#[test]
fn package_workspace_browse_cancellation_and_stale_results_leave_retained_draft_unchanged() {
    for change in ["cancel", "config", "policy", "head"] {
        let (_temporary, config, _) = kyubi_collector::workspace::catalog::fixture();
        let mut backend = Backend::new(&config, None).unwrap();
        let control = controlled(&mut backend, Fault::None);
        // A retained marker is not read in this path; failed work must not replace it.
        std::fs::write(&backend.path, "previous retained bytes").unwrap();
        let previous = std::fs::read(&backend.path).unwrap();
        backend
            .browse(&DeviceId::new("package-source").unwrap(), None)
            .unwrap();
        wait_until(|| control.entered.load(Ordering::SeqCst));
        match change {
            "cancel" => backend.cancel(),
            "config" => {
                let text = std::fs::read_to_string(&config).unwrap();
                std::fs::write(&config, text + "\n# changed during browse\n").unwrap();
            }
            "policy" => {
                let current = kyubi_collector::settings::load(&config).unwrap();
                kyubi_collector::settings::update(
                    &config,
                    current.revision,
                    "security.validity_days",
                    1,
                    Some("fixture-reviewer"),
                )
                .unwrap();
            }
            "head" => {
                std::fs::write(
                    kyubi_collector::state::store(&config),
                    b"changed mapping while browsing",
                )
                .unwrap();
            }
            _ => unreachable!(),
        }
        control.release.notify_one();
        if change == "cancel" {
            wait_until(|| !backend.running.load(Ordering::Acquire));
            assert!(backend.poll().is_none());
        } else {
            assert!(loaded(&mut backend).is_err(), "{change}");
        }
        wait_until(|| control.dropped.load(Ordering::SeqCst) == 1);
        assert_eq!(std::fs::read(&backend.path).unwrap(), previous);
    }
}

#[test]
fn package_workspace_browse_keeps_reviewed_read_options_and_reports_capability_failures() {
    for fault in [
        Fault::None,
        Fault::Representation,
        Fault::Close,
        Fault::Unsupported,
    ] {
        let (_temporary, config, _) = kyubi_collector::workspace::catalog::fixture();
        let mut backend = Backend::new(&config, None).unwrap();
        let original = backend.collection.source_catalog.clone();
        let control = controlled(&mut backend, fault);
        backend
            .browse(&DeviceId::new("package-source").unwrap(), None)
            .unwrap();
        control.release.notify_one();
        let result = loaded(&mut backend);
        if matches!(fault, Fault::None) {
            assert!(result.is_ok());
            assert_eq!(
                backend.collection.source_catalog, original,
                "Discovery defaults never override reviewed read options"
            );
        } else {
            assert!(result.is_err());
            assert_eq!(backend.collection.source_catalog, original);
            assert!(!backend.path.exists());
        }
        wait_until(|| {
            control.dropped.load(Ordering::SeqCst)
                == usize::from(!matches!(fault, Fault::Unsupported))
        });
    }
}

#[test]
fn package_workspace_browse_timeout_releases_its_owned_session_and_unknown_sources_do_not_open() {
    let (_temporary, config, _) = kyubi_collector::workspace::catalog::fixture();
    let current = kyubi_collector::settings::load(&config).unwrap();
    kyubi_collector::settings::update(
        &config,
        current.revision,
        "runtime.browse_timeout_ms",
        200,
        Some("fixture-reviewer"),
    )
    .unwrap();
    let mut backend = Backend::new(&config, None).unwrap();
    let control = controlled(&mut backend, Fault::None);
    backend
        .browse(&DeviceId::new("unknown-source").unwrap(), None)
        .unwrap();
    assert!(loaded(&mut backend).is_err());
    assert!(!control.entered.load(Ordering::SeqCst));
    backend
        .browse(&DeviceId::new("package-source").unwrap(), None)
        .unwrap();
    assert!(loaded(&mut backend).err().unwrap().contains("exceeded"));
    wait_until(|| control.dropped.load(Ordering::SeqCst) == 1);
    assert!(!backend.path.exists());
}
