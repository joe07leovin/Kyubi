//! Real loopback HTTPS, signed fixture releases and the shared process owner; no service runs.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::super::tests::{Box_, data_hash, installed};
use super::*;
use kyubi_process::{Admission, ManagedChild, ProcessSpec};
use kyubi_security::issue::{Identity, KeyUsages, Request};
use std::num::{NonZeroU64, NonZeroUsize};
use std::time::SystemTime;

struct Fixture {
    child: ManagedChild,
    site: Box_,
    settings: Settings,
    client: reqwest::Client,
    base: String,
    requests: PathBuf,
    untouched: String,
}

async fn fixture(mode: &str) -> Fixture {
    let site = installed();
    site.places.save(&Default::default()).unwrap();
    let untouched = data_hash(&site.data);
    let root = site._dir.path().join("release");
    std::fs::create_dir(&root).unwrap();
    let bytes = b"a signed disposable program, never executed";
    let (key, public) = release::new_key().unwrap();
    use sha2::Digest as _;
    let manifest = serde_json::to_vec(&release::Manifest {
        version: release::Version::parse("9.0.0").unwrap(),
        platform: release::this_platform(),
        program: "kyubi".into(),
        size: bytes.len() as u64,
        sha256: kyubi_fs::hex::encode(&sha2::Sha256::digest(bytes)),
    })
    .unwrap();
    std::fs::write(root.join(MANIFEST), &manifest).unwrap();
    std::fs::write(
        root.join(SIGNATURE),
        release::sign(&manifest, &key).unwrap(),
    )
    .unwrap();
    std::fs::write(root.join("kyubi"), bytes).unwrap();
    if mode == "bad-signature" {
        std::fs::write(root.join(SIGNATURE), [0; 64]).unwrap();
    }
    let mut settings = Settings::parse(include_str!("../../update.toml")).unwrap();
    settings.keys = vec![public];
    settings.fetch_connect_ms = NonZeroU64::new(1000).unwrap();
    settings.fetch_idle_ms = NonZeroU64::new(1000).unwrap();
    settings.fetch_total_ms = NonZeroU64::new(3000).unwrap();
    let (certificate, private_key, trusted) = certificate();
    let cert_file = site._dir.path().join("server.pem");
    let key_file = site._dir.path().join("server-key.pem");
    kyubi_fs::save_private(&cert_file, certificate.as_bytes()).unwrap();
    kyubi_fs::save_private(&key_file, private_key.as_bytes()).unwrap();
    let ready = site._dir.path().join("ready");
    let requests = site._dir.path().join("requests.txt");
    let config = site._dir.path().join("server.json");
    std::fs::write(
        &config,
        serde_json::to_vec(&serde_json::json!({
            "root": root, "mode": mode, "certificate": cert_file, "key": key_file,
            "ready": ready, "requests": requests, "hold_seconds": 30,
            "drip_seconds": 0.1, "oversize_bytes": settings.manifest_bytes + 1,
        }))
        .unwrap(),
    )
    .unwrap();
    let spec = ProcessSpec {
        executable: std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
            .expect("configured Python fixture runtime is required")
            .into(),
        arguments: vec![
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/download_fixture.py")
                .into_os_string(),
            "--config".into(),
            config.into_os_string(),
        ],
        environment: std::env::vars_os().collect(),
    };
    let admission = Admission::new(NonZeroUsize::MIN).unwrap();
    let mut child = ManagedChild::spawn(&spec, admission.acquire().unwrap()).unwrap();
    drop(child.get().unwrap().stdin.take());
    let until = tokio::time::Instant::now() + Duration::from_secs(10);
    let port: u16 = loop {
        if let Ok(port) = std::fs::read_to_string(&ready) {
            break port.parse().unwrap();
        }
        assert!(
            child.get().unwrap().try_wait().unwrap().is_none(),
            "HTTPS fixture exited before ready"
        );
        assert!(
            tokio::time::Instant::now() < until,
            "HTTPS fixture did not start"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let client = client(&settings)
        .no_proxy()
        .add_root_certificate(reqwest::Certificate::from_pem(trusted.as_bytes()).unwrap())
        .build()
        .unwrap();
    Fixture {
        child,
        site,
        settings,
        client,
        base: format!("https://127.0.0.1:{port}"),
        requests,
        untouched,
    }
}

fn certificate() -> (String, String, String) {
    static CERTIFICATE: std::sync::OnceLock<(String, String, String)> = std::sync::OnceLock::new();
    CERTIFICATE
        .get_or_init(|| {
            let day = Duration::from_secs(86400);
            let now = SystemTime::now();
            let root = Identity::issue(
                &Request {
                    subject: "CN=disposable-update-authority",
                    not_before: now - day,
                    not_after: now + day,
                    serial: 0,
                    ca: true,
                    key_usage: KeyUsages::KeyCertSign | KeyUsages::CRLSign,
                    extended: &[],
                    dns: &[],
                    ips: &[],
                    uris: &[],
                },
                2048,
                None,
            )
            .unwrap();
            let leaf = Identity::issue(
                &Request {
                    subject: "CN=localhost",
                    not_before: now - day,
                    not_after: now + day,
                    serial: 0,
                    ca: false,
                    key_usage: KeyUsages::DigitalSignature | KeyUsages::KeyEncipherment,
                    extended: &["1.3.6.1.5.5.7.3.1"],
                    dns: &["localhost"],
                    ips: &[std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)],
                    uris: &[],
                },
                2048,
                Some(&root),
            )
            .unwrap();
            (
                format!(
                    "{}{}",
                    leaf.certificate_pem().unwrap(),
                    root.certificate_pem().unwrap()
                ),
                leaf.private_key_pem().unwrap().to_string(),
                root.certificate_pem().unwrap(),
            )
        })
        .clone()
}

impl Fixture {
    fn unchanged(&self) {
        assert_eq!(
            self.site.places.load().unwrap(),
            super::super::places::State::default()
        );
        assert_eq!(
            std::fs::read(self.site.places.root.join("kyubi")).unwrap(),
            b"installed program"
        );
        assert_eq!(data_hash(&self.site.data), self.untouched);
    }

    async fn cleaned(&self) {
        let folder = self.site.places.root.join(STATE_DIR).join("download");
        cleaned(&folder).await;
    }

    async fn stop(mut self) {
        let child = self.child.get().unwrap();
        child.start_kill().unwrap();
        child.wait().await.unwrap();
    }
}

async fn cleaned(folder: &Path) {
    let until = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if !folder.exists() {
            // Cleanup still owns the lease until all filesystem work finishes.
            if kyubi_fs::FileLease::acquire(folder).is_ok() {
                return;
            }
        }
        assert!(
            tokio::time::Instant::now() < until,
            "owned partial download not reconciled"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_returned_storage_file_holds_the_download_lease_until_the_handle_closes() {
    let site = installed();
    let untouched = data_hash(&site.data);
    let owned = Download::prepare(&site.places.root).unwrap();
    let folder = owned.folder.clone();
    let lifetime = Arc::downgrade(&owned);
    let file = create_file(&owned, "held-program").await.unwrap();
    // The requesting future may lose its owner while a completed storage result still owns
    // an open handle. That result must prevent both cleanup and a second leased fetch.
    drop(owned);
    assert!(lifetime.upgrade().is_some());
    assert!(folder.join("held-program").is_file());
    assert!(kyubi_fs::FileLease::acquire(&folder).is_err());
    drop(file);
    cleaned(&folder).await;
    assert!(lifetime.upgrade().is_none());
    assert_eq!(data_hash(&site.data), untouched);
    assert_eq!(
        std::fs::read(site.places.root.join("kyubi")).unwrap(),
        b"installed program"
    );
}

#[tokio::test]
async fn stalled_headers_stalled_body_and_dripping_legal_body_refuse_without_switching() {
    for mode in ["handshake", "headers", "body", "drip"] {
        let fixture = fixture(mode).await;
        let result = download_async(
            &fixture.client,
            &fixture.base,
            &fixture.site.places,
            &fixture.settings,
        )
        .await;
        let error = match result {
            Ok(_) => panic!("{mode} unexpectedly fetched"),
            Err(error) => error,
        };
        if mode == "drip" {
            assert!(error.to_string().contains("fetch_total_ms"), "{error:#}");
        }
        if mode == "handshake" {
            assert!(!error.to_string().contains("fetch_total_ms"));
            assert!(
                error.chain().any(|cause| cause
                    .downcast_ref::<reqwest::Error>()
                    .is_some_and(reqwest::Error::is_timeout)),
                "{error:#}"
            );
        }
        fixture.cleaned().await;
        fixture.unchanged();
        fixture.stop().await;
    }
}

#[tokio::test]
async fn valid_signed_transfer_is_kept_for_verification_then_owned_files_are_cleaned() {
    let fixture = fixture("good").await;
    let downloaded = download_async(
        &fixture.client,
        &fixture.base,
        &fixture.site.places,
        &fixture.settings,
    )
    .await
    .unwrap();
    let trust = release::Trust::new(
        &fixture.settings.keys,
        fixture.settings.manifest_bytes,
        fixture.settings.program_bytes,
    )
    .unwrap();
    release::check(
        &downloaded,
        &trust,
        &release::this_platform(),
        release::Version::parse("0.1.0").unwrap(),
        false,
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&fixture.requests)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["/release.json", "/release.sig", "/kyubi"]
    );
    fixture.unchanged();
    drop(downloaded);
    fixture.cleaned().await;
    fixture.stop().await;
}

#[tokio::test]
async fn bad_signature_and_excess_size_refuse_before_requesting_a_program() {
    for mode in ["bad-signature", "oversize"] {
        let fixture = fixture(mode).await;
        assert!(
            download_async(
                &fixture.client,
                &fixture.base,
                &fixture.site.places,
                &fixture.settings
            )
            .await
            .is_err()
        );
        let requests = std::fs::read_to_string(&fixture.requests).unwrap();
        assert!(!requests.lines().any(|path| path == "/kyubi"));
        fixture.cleaned().await;
        fixture.unchanged();
        fixture.stop().await;
    }
}

#[tokio::test]
async fn cancellation_discards_the_owned_transfer_without_touching_the_active_version() {
    let fixture = fixture("body").await;
    {
        let transfer = download_async(
            &fixture.client,
            &fixture.base,
            &fixture.site.places,
            &fixture.settings,
        );
        tokio::pin!(transfer);
        tokio::select! {
            _ = &mut transfer => panic!("stalled transfer finished before cancellation"),
            _ = async {
                while !fixture.requests.exists() { tokio::time::sleep(Duration::from_millis(10)).await; }
            } => {}
        }
    }
    // Dropping the future cancels network work; the last storage owner cleans and releases.
    fixture.cleaned().await;
    fixture.unchanged();
    fixture.stop().await;
}

#[tokio::test]
async fn transfer_keeps_https_and_certificate_verification_required() {
    let fixture = fixture("good").await;
    let untrusted = client(&fixture.settings).no_proxy().build().unwrap();
    assert!(
        download_async(
            &untrusted,
            &fixture.base,
            &fixture.site.places,
            &fixture.settings
        )
        .await
        .is_err()
    );
    fixture.cleaned().await;
    let cleartext = fixture.base.replacen("https://", "http://", 1);
    assert!(
        download_async(
            &fixture.client,
            &cleartext,
            &fixture.site.places,
            &fixture.settings
        )
        .await
        .is_err()
    );
    fixture.cleaned().await;
    assert!(
        !fixture.requests.exists(),
        "untrusted/cleartext requests reached HTTP handling"
    );
    fixture.unchanged();
    fixture.stop().await;
}

#[test]
fn old_update_settings_inherit_fetch_policy_and_invalid_explicit_budgets_refuse() {
    let mut older: toml::Table = toml::from_str(include_str!("../../update.toml")).unwrap();
    let names = ["fetch_connect_ms", "fetch_idle_ms", "fetch_total_ms"];
    for name in names {
        older.remove(name);
    }
    let inherited = Settings::parse(&toml::to_string(&older).unwrap()).unwrap();
    let shipped = Settings::parse(include_str!("../../update.toml")).unwrap();
    assert_eq!(inherited.fetch_connect_ms, shipped.fetch_connect_ms);
    assert_eq!(inherited.fetch_idle_ms, shipped.fetch_idle_ms);
    assert_eq!(inherited.fetch_total_ms, shipped.fetch_total_ms);
    for name in names {
        let mut invalid = older.clone();
        invalid.insert(name.into(), toml::Value::Integer(0));
        assert!(Settings::parse(&toml::to_string(&invalid).unwrap()).is_err());
    }
    older.insert("fetch_idle_ms".into(), toml::Value::Integer(i64::MAX));
    assert!(Settings::parse(&toml::to_string(&older).unwrap()).is_err());
}
