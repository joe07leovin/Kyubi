//! Where a release comes from: a folder (a share, a USB stick: also an air-gapped site's way) or
//! an https address. A download goes to the update folder under the program folder, never the
//! data folder; the manifest's signature is checked before the program it names is fetched, and
//! every file is read up to the settings' caps.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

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

/// A folder holding the release: the source folder itself, or a fresh download of it.
pub fn fetch(source: &Source, places: &Places, settings: &Settings) -> anyhow::Result<Fetched> {
    match source {
        Source::Folder(folder) => Ok(Fetched {
            folder: folder.clone(),
            _download: None,
        }),
        Source::Https(base) => download(base, places, settings),
    }
}

/// Holds the acquired release through signature checking/staging. Only an owned download
/// is removed when this value goes away; a mounted/operator release folder is never changed.
pub struct Fetched {
    folder: PathBuf,
    _download: Option<Arc<Download>>,
}

impl std::ops::Deref for Fetched {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.folder
    }
}

struct Download {
    parent: PathBuf,
    folder: PathBuf,
    lease: Option<kyubi_fs::FileLease>,
}

// Field drop order matters: the file closes before its last download-owner reference.
// A cancelled blocking job can return a file into an unclaimed task result; that result
// must keep the lease too, rather than beginning directory cleanup around an open handle.
struct Opened {
    file: std::fs::File,
    _download: Arc<Download>,
}

impl Download {
    fn prepare(root: &Path) -> anyhow::Result<Arc<Self>> {
        let root = root
            .canonicalize()
            .context("cannot resolve the program folder")?;
        let parent = root.join(STATE_DIR);
        kyubi_fs::create_dir_durable(&parent)?;
        anyhow::ensure!(
            parent.canonicalize()? == parent,
            "update folder redirects outside the program folder"
        );
        // Hold through transfer, release verification and staging. A timed-out blocking
        // storage call also keeps this lease, so a retry cannot race its late cleanup.
        let lease = kyubi_fs::FileLease::acquire(&parent.join("download"))?;
        let owned = Arc::new(Self {
            folder: parent.join("download"),
            parent,
            lease: Some(lease),
        });
        owned.clear()?;
        kyubi_fs::create_dir_durable(&owned.folder)?;
        Ok(owned)
    }

    fn clear(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.folder == self.parent.join("download"),
            "invalid download ownership"
        );
        match std::fs::symlink_metadata(&self.folder) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
            Ok(metadata) => anyhow::ensure!(
                metadata.is_dir() && !metadata.file_type().is_symlink(),
                "download folder is not an owned directory"
            ),
        }
        anyhow::ensure!(
            self.folder.canonicalize()? == self.folder,
            "download folder redirects outside update storage"
        );
        // The release format is exactly two metadata files and one program. Collect only
        // that structural bound; unexpected contents refuse before any existing file is removed.
        const ENCODED_RELEASE_FILES: usize = [MANIFEST, SIGNATURE].len() + 1;
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&self.folder)? {
            let entry = entry?;
            let metadata = std::fs::symlink_metadata(entry.path())?;
            anyhow::ensure!(
                metadata.file_type().is_file(),
                "unexpected entry in download storage"
            );
            anyhow::ensure!(
                files.len() < ENCODED_RELEASE_FILES,
                "unexpected files in download storage"
            );
            files.push(entry.path());
        }
        for file in files {
            std::fs::remove_file(file)?;
        }
        std::fs::remove_dir(&self.folder)?;
        kyubi_fs::sync_dir(&self.parent)?;
        Ok(())
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        let Some(lease) = self.lease.take() else {
            return;
        };
        let parent = self.parent.clone();
        let folder = self.folder.clone();
        // Cleanup is filesystem work too. The lease moves with it: a failed/cancelled
        // transfer cannot release admission before its outstanding storage and cleanup end.
        let cleanup = move || {
            let owned = Self {
                parent,
                folder,
                lease: None,
            };
            if let Err(error) = owned.clear() {
                eprintln!("kyubi update: incomplete download cleanup: {error:#}");
            }
            drop(lease);
        };
        // Independent of the download runtime: it may already have shut down after timeout.
        if let Err(error) = std::thread::Builder::new()
            .name("kyubi-update-cleanup".into())
            .spawn(cleanup)
        {
            // The next leased fetch reconciles retained partial files; never switch on them.
            eprintln!("kyubi update: download cleanup could not start: {error}");
        }
    }
}

fn client(settings: &Settings) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_millis(settings.fetch_connect_ms.get()))
        .read_timeout(Duration::from_millis(settings.fetch_idle_ms.get()))
        .timeout(Duration::from_millis(settings.fetch_total_ms.get()))
}

fn download(base: &str, places: &Places, settings: &Settings) -> anyhow::Result<Fetched> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let client = client(settings).build()?;
    let result = runtime.block_on(download_async(&client, base, places, settings));
    // A filesystem syscall cannot be forcefully cancelled. Its owner retains the lease
    // and cleans its partial files after it ends; it must not freeze this async runtime.
    runtime.shutdown_background();
    result
}

async fn disk<T, F>(owned: Arc<Download>, work: F) -> anyhow::Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> anyhow::Result<T> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let _owned = owned;
        work()
    })
    .await
    .context("download storage worker stopped")?
}

async fn download_async(
    client: &reqwest::Client,
    base: &str,
    places: &Places,
    settings: &Settings,
) -> anyhow::Result<Fetched> {
    let until = tokio::time::Instant::now()
        .checked_add(Duration::from_millis(settings.fetch_total_ms.get()))
        .context("fetch_total_ms deadline cannot be represented")?;
    let result = tokio::time::timeout_at(until, async {
        let root = places.root.clone();
        let owned = tokio::task::spawn_blocking(move || Download::prepare(&root))
            .await
            .context("download preparation stopped")??;
        get(
            client,
            &format!("{base}/{MANIFEST}"),
            &owned,
            MANIFEST,
            settings.manifest_bytes,
        )
        .await?;
        // Ed25519 signatures have a fixed 64-byte wire representation, not a tuning limit.
        get(
            client,
            &format!("{base}/{SIGNATURE}"),
            &owned,
            SIGNATURE,
            64,
        )
        .await?;
        let trust = release::Trust::new(
            &settings.keys,
            settings.manifest_bytes,
            settings.program_bytes,
        )
        .map_err(anyhow::Error::new)?;
        let folder = owned.folder.clone();
        let manifest = disk(owned.clone(), move || {
            release::signed_manifest(&folder, &trust).map_err(anyhow::Error::new)
        })
        .await?;
        // No program name/size/address from an unverified manifest reaches the request path.
        get(
            client,
            &format!("{base}/{}", manifest.program),
            &owned,
            &manifest.program,
            manifest.size,
        )
        .await?;
        Ok::<_, anyhow::Error>(Fetched {
            folder: owned.folder.clone(),
            _download: Some(owned),
        })
    })
    .await;
    let expired = "update fetch exceeded fetch_total_ms; owned incomplete files are discarded";
    // Timer wakes can coincide: timeout_at polls the inner future first. A client/body
    // timeout ready on that same wake must not hide an already-expired whole-fetch budget.
    // A success on/after the deadline refuses too; no clock grace or retry is introduced.
    if tokio::time::Instant::now() >= until {
        match result {
            Ok(Err(error)) => Err(error.context(expired)),
            _ => anyhow::bail!(expired),
        }
    } else {
        result.context(expired)?
    }
}

/// One file, at most `cap` bytes. One owned blocking storage operation can be in flight
/// per leased download; no unbounded queue of file writes is detached from the transfer.
async fn get(
    client: &reqwest::Client,
    url: &str,
    owned: &Arc<Download>,
    name: &str,
    cap: u64,
) -> anyhow::Result<()> {
    use std::io::Write as _;
    anyhow::ensure!(release::plain_name(name), "release file has no plain name");
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(reqwest::Error::without_url)
        .context("cannot fetch a release file")?
        .error_for_status()
        .map_err(reqwest::Error::without_url)?;
    anyhow::ensure!(
        response.content_length().is_none_or(|n| n <= cap),
        "release file is larger than the settings allow"
    );
    let mut file = create_file(owned, name).await?;
    let mut received = 0_u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)
        .context("release transfer stopped before completion")?
    {
        received = received
            .checked_add(u64::try_from(chunk.len())?)
            .context("release size overflow")?;
        anyhow::ensure!(
            received <= cap,
            "release file is larger than the settings allow"
        );
        file = disk(owned.clone(), move || {
            file.file.write_all(&chunk)?;
            Ok(file)
        })
        .await?;
    }
    let folder = owned.folder.clone();
    disk(owned.clone(), move || {
        file.file.sync_all()?;
        drop(file);
        kyubi_fs::sync_dir(&folder)?;
        Ok(())
    })
    .await
}

async fn create_file(owned: &Arc<Download>, name: &str) -> anyhow::Result<Opened> {
    anyhow::ensure!(release::plain_name(name), "release file has no plain name");
    let to = owned.folder.join(name);
    let download = owned.clone();
    disk(owned.clone(), move || {
        Ok(Opened {
            file: std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(to)?,
            _download: download,
        })
    })
    .await
}

#[cfg(test)]
#[path = "fetch_tests.rs"]
mod network_tests;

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
