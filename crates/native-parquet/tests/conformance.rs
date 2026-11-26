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
