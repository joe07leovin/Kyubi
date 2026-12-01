//! Installed package, sealed-delivery contract and durable destination fault.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_core::{LogId, SeqId};
use kyubi_sink_process::{
    Delivery, DeliveryFactory, Error, Host,
    conformance::{self, Fixture, RecordedDelivery},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

struct Installed {
    package: conformance::InstalledFixture,
    host: Host,
    root: tempfile::TempDir,
    archive: PathBuf,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
}
impl Installed {
    fn new() -> Arc<Self> {
        let root = tempfile::tempdir().unwrap();
        let package = conformance::install_native(
            root.path(),
            Path::new(env!("CARGO_BIN_EXE_native-parquet")),
            native_parquet::manifest,
        )
        .unwrap();
        let archive = root.path().join("readings");
        fs::create_dir(&archive).unwrap();
        let mut settings = package.package.manifest.setup.initial_draft().unwrap();
        settings
            .values
            .insert("destination".into(), archive.to_str().unwrap().into());
        settings
            .values
            .insert("plaintext".into(), "approved".into());
        let host = conformance::installed_host(&package, settings, Default::default()).unwrap();
        Arc::new(Self {
            package,
            host,
            root,
            archive,
            confirmed: Arc::default(),
        })
    }
}
#[async_trait]
impl DeliveryFactory for Installed {
    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error> {
        Ok(Box::new(RecordedDelivery::new(
            self.host.open(log).await?,
            self.policy(),
            self.confirmed.clone(),
        )))
    }
}
impl Fixture for Installed {
    fn installation(&self) -> Option<&conformance::InstalledFixture> {
        Some(&self.package)
    }
    fn directory(&self) -> &Path {
        self.root.path()
    }
    fn policy(&self) -> kyubi_adapter_contract::adapter_sink::DeliveryPolicy {
        self.package
            .package
            .manifest
            .sink
            .as_ref()
            .unwrap()
            .policy
            .clone()
    }
    fn confirmed(&self) -> Vec<SeqId> {
        self.confirmed.lock().unwrap().clone()
    }
    fn available(&self, on: bool) {
        let offline = self.root.path().join("offline");
        if on {
            fs::remove_file(&self.archive).unwrap();
            fs::rename(offline, &self.archive).unwrap();
        } else {
            fs::rename(&self.archive, offline).unwrap();
            fs::write(&self.archive, []).unwrap();
        }
    }
}
#[tokio::test]
async fn installed_archive_passes_sealed_delivery_contract() {
    conformance::contract(Installed::new(), Installed::new(), Installed::new()).await;
}

/// An archive a removal keeps paused reaches the host as `Held` over the package's own
/// protocol (the package's `open` answers held, not failed): the host shows the output held with
/// the reason in plain words and spends no restart on it.
#[tokio::test]
async fn a_held_archive_reaches_the_host_as_held_over_the_package_wire() {
    use sha2::{Digest, Sha256};
    let installed = Installed::new();
    let log = kyubi_core::testing::sample_log();
    let v2 = installed
        .archive
        .join(
            kyubi_core::Hash32::from_bytes(Sha256::digest(log.to_string().as_bytes()).into())
                .to_string(),
        )
        .join("v2");
    fs::create_dir_all(&v2).unwrap();
    let zeros = "0".repeat(64);
    let counts = serde_json::json!({"written": 0, "not_sent": 0, "refused": 0});
    let manifest = serde_json::json!({
        "version": 2,
        "log": log.to_string(),
        "genesis": log.genesis().to_string(),
        "start": {"position": 1},
        "frontier": {"next": 1, "last_hash": zeros},
        "open": {"first": 1, "rows": 0, "digest": zeros, "counts": counts, "parts": []},
        "chapters": {"count": 0},
        "counts": counts,
        "retired": [],
        "orphans": {"count": 0, "bytes": 0},
        "hold": {
            "removal": "removal-1",
            "signed_by": "the plant engineer",
            "signature": "00",
            "at": 7,
            "merge": false
        }
    });
    fs::write(v2.join("manifest.json"), manifest.to_string()).unwrap();
    let error = match installed.host.open(&log).await {
        Err(error) => error,
        Ok(_) => panic!("a held archive was opened for delivery"),
    };
    let Error::Held(held) = error else {
        panic!("a held archive did not reach the host as held: {error}");
    };
    assert!(
        held.reason
            .contains("A removal hold keeps this archive paused"),
        "{}",
        held.reason
    );
    assert!(held.details.contains("removal-1"), "{}", held.details);
}
