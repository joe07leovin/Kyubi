//! The unchanged sealed-delivery suite against the installed CSV package, plus
//! its file rules: no row twice after a replay, torn rows cut, files never shared.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use async_trait::async_trait;
use kyubi_core::{LogId, SeqId, credentials::CredentialValues};
use kyubi_sink_process::{
    Delivery, DeliveryFactory, Error, Host,
    conformance::{self, Fixture, RecordedDelivery},
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

struct Installed {
    installation: conformance::InstalledFixture,
    host: Host,
    directory: tempfile::TempDir,
    folder: PathBuf,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
}

fn settings(
    package: &conformance::InstalledFixture,
    folder: &Path,
) -> kyubi_core::connection_setup::SetupDraft {
    let mut settings = package.package.manifest.setup.initial_draft().unwrap();
    settings
        .values
        .insert("directory".into(), folder.display().to_string());
    settings
}

fn install(directory: &Path) -> conformance::InstalledFixture {
    conformance::install_native(
        directory,
        Path::new(env!("CARGO_BIN_EXE_native-csv-out")),
        native_csv_out::manifest,
    )
    .unwrap()
}

impl Installed {
    fn new() -> Arc<Self> {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("csv");
        std::fs::create_dir(&folder).unwrap();
        let installation = install(directory.path());
        let host = conformance::installed_host(
            &installation,
            settings(&installation, &folder),
            CredentialValues::new(),
        )
        .unwrap();
        Arc::new(Self {
            installation,
            host,
            directory,
            folder,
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
        Some(&self.installation)
    }
    fn policy(&self) -> kyubi_core::adapter_sink::DeliveryPolicy {
        native_csv_out::delivery().unwrap()
    }
    /// The disk is unavailable while the folder is moved away.
    fn available(&self, available: bool) {
        let away = self.folder.with_extension("offline");
        if available && away.exists() {
            std::fs::rename(&away, &self.folder).unwrap();
        } else if !available && self.folder.exists() {
            std::fs::rename(&self.folder, &away).unwrap();
        }
    }
    fn confirmed(&self) -> Vec<SeqId> {
        self.confirmed.lock().unwrap().clone()
    }
    fn directory(&self) -> &Path {
        self.directory.path()
    }
}

#[tokio::test]
async fn csv_passes_unchanged_delivery_suite() {
    conformance::contract(Installed::new(), Installed::new(), Installed::new()).await;
}

#[tokio::test]
async fn undeclared_shape_and_relative_folder_are_refused() {
    let directory = tempfile::tempdir().unwrap();
    let package = install(directory.path());
    let mut shape = settings(&package, directory.path());
    shape
        .values
        .insert("payload_shape".into(), "undeclared-fixture-shape".into());
    assert!(
        matches!(conformance::installed_host(&package, shape, CredentialValues::new()), Err(Error::Detail(cause)) if cause.contains("Undeclared"))
    );
    let relative = settings(&package, Path::new("relative/folder"));
    let host = conformance::installed_host(&package, relative, CredentialValues::new());
    let refused = match host {
        Err(error) => error.to_string(),
        Ok(host) => host
            .open(&kyubi_core::testing::sample_log())
            .await
            .err()
            .expect("a relative folder must be refused")
            .to_string(),
    };
    assert!(refused.contains("absolute"), "{refused}");
}

#[tokio::test]
async fn a_replay_writes_no_row_twice_and_a_torn_row_is_cut() {
    use kyubi_sink_process::server::Backend;
    let directory = tempfile::tempdir().unwrap();
    let log = kyubi_core::testing::sample_log();
    let mut draft = native_csv_out::declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    draft
        .values
        .insert("directory".into(), directory.path().display().to_string());
    let sealed = kyubi_core::testing::sealed_chain(&log, 5);
    let mut first = native_csv_out::Native::default();
    first
        .open(log.clone(), draft.clone(), vec![], CredentialValues::new())
        .await
        .unwrap();
    first.deliver(sealed[..3].to_vec()).await.unwrap();
    let path = directory
        .path()
        .join(native_csv_out::file_name("kyubi-", &log));
    // A crash in the middle of the next append leaves half a row behind.
    let layout = native_csv_out::layout("").unwrap();
    let torn = native_csv_out::row(&layout, &log, &sealed[3]);
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(&torn.as_bytes()[..torn.len() / 2])
        .unwrap();
    let mut second = native_csv_out::Native::default();
    second
        .open(log.clone(), draft, vec![], CredentialValues::new())
        .await
        .unwrap();
    // The host replays from its own saved position: 2..=5.
    assert_eq!(second.deliver(sealed[1..].to_vec()).await.unwrap().get(), 5);
    let text = std::fs::read_to_string(&path).unwrap();
    let rows: Vec<_> = text
        .lines()
        .skip(1)
        .map(|line| native_csv_out::parse(&layout, line).unwrap())
        .collect();
    assert_eq!(text.lines().next(), Some("sequence,log,key,kind,evidence"));
    assert_eq!(
        rows.iter().map(|row| row.0).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5]
    );
    for (row, envelope) in rows.iter().zip(&sealed) {
        assert_eq!(row.2, envelope.to_bytes());
    }
}

#[tokio::test]
async fn a_site_layout_renames_reorders_and_drops_columns() {
    use kyubi_sink_process::server::Backend;
    // The site's documents reach the package as reviewed package data, in a child run.
    let documents = [
        (
            "site.toml",
            "[[output]]\nname = \"evidence_b64\"\nfield = \"evidence\"\n[[output]]\nname = \"position\"\nfield = \"sequence\"\n[[output]]\nname = \"source log\"\nfield = \"log\"\n[[output]]\nname = \"observed_ms\"\nfield = \"observed_time\"\n",
        ),
        (
            "no-log.toml",
            "[[output]]\nname = \"e\"\nfield = \"evidence\"\n[[output]]\nname = \"s\"\nfield = \"sequence\"\n",
        ),
    ];
    let in_child = kyubi_sink_layout::testing::with_documents(
        "a_site_layout_renames_reorders_and_drops_columns",
        &documents,
    );
    let directory = tempfile::tempdir().unwrap();
    let folder = directory.path().join("csv");
    std::fs::create_dir(&folder).unwrap();
    let log = kyubi_core::testing::sample_log();
    let mut draft = native_csv_out::declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    draft
        .values
        .insert("directory".into(), folder.display().to_string());
    draft.values.insert("layout".into(), "site.toml".into());
    if !in_child {
        let missing = native_csv_out::Native::default()
            .validate(draft)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            missing.contains("not in this package's reviewed data"),
            "{missing}"
        );
        return;
    }
    let sealed = kyubi_core::testing::sealed_chain(&log, 3);
    let mut first = native_csv_out::Native::default();
    first
        .open(log.clone(), draft.clone(), vec![], CredentialValues::new())
        .await
        .unwrap();
    first.deliver(sealed[..2].to_vec()).await.unwrap();
    // Reopened under the same layout, a replay writes no row twice.
    let mut second = native_csv_out::Native::default();
    second
        .open(log.clone(), draft.clone(), vec![], CredentialValues::new())
        .await
        .unwrap();
    assert_eq!(second.deliver(sealed.clone()).await.unwrap().get(), 3);
    let path = folder.join(native_csv_out::file_name("kyubi-", &log));
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text.lines().next(),
        Some("evidence_b64,position,source log,observed_ms")
    );
    let layout = native_csv_out::layout("site.toml").unwrap();
    let rows: Vec<_> = text
        .lines()
        .skip(1)
        .map(|line| native_csv_out::parse(&layout, line).unwrap())
        .collect();
    assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(rows[2].2, sealed[2].to_bytes());
    // The same file under the shipped layout is refused, naming the cause.
    draft.values.insert("layout".into(), String::new());
    let refused = native_csv_out::Native::default()
        .open(log.clone(), draft.clone(), vec![], CredentialValues::new())
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("other columns"), "{refused}");
    // A layout without the log column cannot check who owns a file.
    draft.values.insert("layout".into(), "no-log.toml".into());
    let refused = native_csv_out::Native::default()
        .validate(draft)
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("drops field log"), "{refused}");
}

use std::io::Write as _;
