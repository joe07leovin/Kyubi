//! Composition of the central role; no source or command gateway is constructed here.
use kyubi_core::credentials::CredentialProvider;
use kyubi_nexo::settings::Clock;
use serde::Deserialize;
use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::Arc,
};
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Role {
    Central,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Authority {
    certificate: PathBuf,
    sha256: String,
    #[serde(deserialize_with = "kyubi_core::credentials::deserialize_reference")]
    private_key_reference: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    role: Role,
    runtime_threads: NonZeroUsize,
    authority: Authority,
    engine: kyubi_nexo::settings::Settings,
    door: kyubi_front_door::settings::Settings,
}
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("Plant configuration failed: {0}")]
    Existing(#[from] anyhow::Error),
    #[error("Plant evidence read failed: {0}")]
    Read(#[from] kyubi_core::ReadError),
    #[error("Site observation failed: {0}")]
    Api(#[from] kyubi_engine_api::Error),
    #[error("Site output failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Central configuration I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Central settings are not UTF-8: {0}")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("Central settings are invalid: {0}")]
    Settings(#[from] toml::de::Error),
    #[error("Central credential is unavailable: {0}")]
    Credential(#[from] kyubi_core::credentials::CredentialError),
    #[error("Central certificate preparation failed: {0}")]
    Certificate(#[from] kyubi_security::Error),
    #[error("Central owner failed: {0}")]
    Owner(#[from] kyubi_nexo::error::Error),
    #[error("Central front door failed: {0}")]
    Door(#[from] kyubi_front_door::settings::StartError),
}
/// Wall time is captured at the composition boundary; central logic only sees the injected clock.
#[derive(Debug)]
struct SystemClock;
impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }
}
/// Start only the configured central role.
///
/// # Errors
/// Returns configuration, identity, storage-safety, listener or shutdown failures with their causes.
pub(crate) fn run(path: &Path, credentials: Arc<dyn CredentialProvider>) -> Result<(), Error> {
    let bytes = kyubi_fs::read_bounded(
        path,
        crate::settings::bootstrap().runtime.runtime_input_max_bytes,
    )?;
    let settings: Settings = toml::from_str(std::str::from_utf8(&bytes)?)?;
    let Role::Central = settings.role;
    let material = kyubi_security::Material::read_pinned(
        &settings.authority.certificate,
        &settings.authority.sha256,
        settings.engine.certificate_bytes,
    )?;
    let secret = credentials.resolve(
        &settings.authority.private_key_reference,
        settings.engine.certificate_bytes,
    )?;
    let authority = kyubi_security::issue::Identity::from_pem(material.bytes(), secret.expose())?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let copies = kyubi_nexo::WalCopies::new(
        settings.engine.clone(),
        clock.clone(),
        Arc::new(crate::replica::ImportAlarms),
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(settings.runtime_threads.get())
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let service =
            kyubi_nexo::Service::start(settings.engine, clock, authority, Box::new(copies)).await?;
        let engine = kyubi_front_door::Engine {
            link: Some(service.clone()),
            link_admin: Some(service.clone()),
            look: service.clone(),
            audit: service.clone(),
            jobs: None,
            run: None,
            setup: None,
            context: None,
            act: None,
            move_data: None,
        };
        let server = kyubi_front_door::Server::bind(settings.door, engine, credentials).await?;
        println!(
            "READY {} (central verified copies; no sources)",
            server.local_addr()?
        );
        let stop = tokio_util::sync::CancellationToken::new();
        let signal = tokio::spawn(crate::run::stop_on_signal(stop.clone()));
        let served = server.serve(stop.cancelled()).await;
        let closed = service.shutdown().await;
        signal.abort();
        served?;
        closed?;
        Ok(())
    })
}
