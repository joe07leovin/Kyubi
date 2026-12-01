//! Where a release comes from: a folder (a share, a USB stick: also an air-gapped site's way) or
//! an https address. A download goes to the update folder under the program folder, never the
//! data folder; the manifest's signature is checked before the program it names is fetched, and
//! every file is read up to the settings' caps.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use kyubi_security::release::{self, MANIFEST, SIGNATURE};

use super::places::{Places, STATE_DIR};
use super::settings::Settings;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Folder(PathBuf),
    Https(String),
}

/// The update source in the settings; none is built in.
pub fn source_of(settings: &Settings) -> anyhow::Result<Source> {
    let source = settings.source.trim();
    anyhow::ensure!(
        !source.is_empty(),
        "no update source is set in update.toml; update from a release folder with `--file`"
    );
    if source.starts_with("https://") {
        Ok(Source::Https(source.trim_end_matches('/').to_owned()))
    } else {
        Ok(Source::Folder(PathBuf::from(source)))
    }
}

/// A source folder, or owned temporary files that remain leased until their caller finishes.
pub struct ReleaseFolder {
    folder: PathBuf,
    _storage: Option<super::fetch_storage::Client>,
}
impl ReleaseFolder {
    pub fn local(folder: PathBuf) -> Self {
        Self {
            folder,
            _storage: None,
        }
    }
    pub fn path(&self) -> &Path {
        &self.folder
    }
}

/// Download without changing the installed version. Temporary storage has one owner.
pub fn fetch(
    source: &Source,
    places: &Places,
    settings: &Settings,
) -> anyhow::Result<ReleaseFolder> {
    match source {
        Source::Folder(folder) => Ok(ReleaseFolder::local(folder.clone())),
        Source::Https(base) => {
            let tls = kyubi_protocol::http_client_config(kyubi_protocol::HttpTrust::Platform, None)
                .map_err(|e| anyhow::anyhow!(e))?;
            let client = reqwest::Client::builder()
                .tls_backend_preconfigured(tls)
                .https_only(true)
                .connect_timeout(std::time::Duration::from_millis(
                    settings.fetch.connect_ms.get(),
                ))
                .build()?;
            download(base, places, settings, client, None)
        }
    }
}

fn download(
    base: &str,
    places: &Places,
    settings: &Settings,
    client: reqwest::Client,
    storage: Option<super::fetch_storage::Client>,
) -> anyhow::Result<ReleaseFolder> {
    let folder = places.root.join(STATE_DIR).join("download");
    let mut storage = match storage {
        Some(storage) => storage,
        None => super::fetch_storage::Client::disk(folder.clone(), settings.fetch.storage_queue)?,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let budget = std::time::Duration::from_millis(settings.fetch.total_ms.get());
        let until = tokio::time::Instant::now()
            .checked_add(budget)
            .ok_or_else(|| anyhow::anyhow!("fetch total budget cannot be represented"))?;
        match tokio::time::timeout_at(until, transfer(base, settings, &client, &storage)).await {
            Ok(result) => result,
            Err(_) => anyhow::bail!(
                "fetch total time budget exceeded ({} ms)",
                settings.fetch.total_ms
            ),
        }
    });
    // DNS may use Tokio's blocking pool. Its in-flight OS call cannot be interrupted;
    // dropping a runtime normally waits for it, defeating the captured total deadline.
    runtime.shutdown_background();
    match result {
        Ok(()) => Ok(ReleaseFolder {
            folder,
            _storage: Some(storage),
        }),
        Err(error) => {
            storage.cancel();
            let state = if storage.is_finished() {
                "temporary cleanup finished"
            } else {
                "temporary cleanup requested; any owned files remain leased until I/O and cleanup finish"
            };
            Err(error.context(state))
        }
    }
}

async fn transfer(
    base: &str,
    settings: &Settings,
    client: &reqwest::Client,
    storage: &super::fetch_storage::Client,
) -> anyhow::Result<()> {
    use super::fetch_storage::{Action, Answer};
    storage.call(Action::Prepare).await?;
    get(
        client,
        base,
        MANIFEST,
        settings.manifest_bytes,
        settings,
        storage,
    )
    .await?;
    // Ed25519 signatures have a fixed 64-byte format; this is not an operating limit.
    get(client, base, SIGNATURE, 64, settings, storage).await?;
    let trust = release::Trust::new(
        &settings.keys,
        settings.manifest_bytes,
        settings.program_bytes,
    )?;
    let Answer::Manifest(manifest) = storage.call(Action::Verify(trust)).await? else {
        anyhow::bail!("download storage returned no verified manifest");
    };
    get(
        client,
        base,
        &manifest.program,
        manifest.size,
        settings,
        storage,
    )
    .await
}

async fn idle<T>(
    settings: &Settings,
    future: impl std::future::Future<Output = T>,
) -> anyhow::Result<T> {
    tokio::time::timeout(
        std::time::Duration::from_millis(settings.fetch.idle_ms.get()),
        future,
    )
    .await
    .map_err(|_| {
        anyhow::anyhow!(
            "fetch idle time budget exceeded ({} ms)",
            settings.fetch.idle_ms
        )
    })
}

/// Streaming byte admission before bounded, serial blocking writes. Only the total
/// deadline governs slow local storage; idle measures network progress, not disk speed.
async fn get(
    client: &reqwest::Client,
    base: &str,
    name: &str,
    cap: u64,
    settings: &Settings,
    storage: &super::fetch_storage::Client,
) -> anyhow::Result<()> {
    use super::fetch_storage::Action;
    let mut response = idle(settings, client.get(format!("{base}/{name}")).send())
        .await?
        .map_err(|error| error.without_url())
        .context("download request failed")?
        .error_for_status()
        .map_err(|error| error.without_url())?;
    anyhow::ensure!(
        response.content_length().is_none_or(|n| n <= cap),
        "download exceeds its byte cap"
    );
    storage.call(Action::Open(name.to_owned())).await?;
    let mut received = 0_u64;
    while let Some(chunk) = idle(settings, response.chunk())
        .await?
        .map_err(|error| error.without_url())?
    {
        received = received
            .checked_add(u64::try_from(chunk.len())?)
            .ok_or_else(|| anyhow::anyhow!("download byte count overflow"))?;
        anyhow::ensure!(received <= cap, "download exceeds its byte cap");
        for bytes in chunk.chunks(settings.fetch.buffer_bytes.get()) {
            storage.call(Action::Write(bytes.to_vec())).await?;
        }
    }
    storage.call(Action::Sync).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_a_folder_or_https_and_none_is_built_in() {
        let shipped = include_str!("../../update.toml");
        let none = Settings::parse(shipped).unwrap();
        assert!(source_of(&none).is_err());
        let https = Settings::parse(&shipped.replace(
            "source = \"\"",
            "source = \"https://updates.example/kyubi/\"",
        ))
        .unwrap();
        assert_eq!(
            source_of(&https).unwrap(),
            Source::Https("https://updates.example/kyubi".into())
        );
        let folder =
            Settings::parse(&shipped.replace("source = \"\"", "source = \"/mnt/updates\""))
                .unwrap();
        assert_eq!(
            source_of(&folder).unwrap(),
            Source::Folder("/mnt/updates".into())
        );
    }
}

#[cfg(test)]
#[path = "fetch_tests.rs"]
mod download_tests;
