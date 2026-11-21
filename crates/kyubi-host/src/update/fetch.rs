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

/// A folder holding the release: the source folder itself, or a fresh download of it.
pub fn fetch(source: &Source, places: &Places, settings: &Settings) -> anyhow::Result<PathBuf> {
    match source {
        Source::Folder(folder) => Ok(folder.clone()),
        Source::Https(base) => download(base, places, settings),
    }
}

fn download(base: &str, places: &Places, settings: &Settings) -> anyhow::Result<PathBuf> {
    let folder = places.root.join(STATE_DIR).join("download");
    let _ = std::fs::remove_dir_all(&folder);
    kyubi_fs::create_dir_durable(&folder)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let client = reqwest::Client::builder().https_only(true).build()?;
    runtime.block_on(async {
        get(
            &client,
            &format!("{base}/{MANIFEST}"),
            &folder.join(MANIFEST),
            settings.manifest_bytes,
        )
        .await?;
        get(
            &client,
            &format!("{base}/{SIGNATURE}"),
            &folder.join(SIGNATURE),
            64,
        )
        .await?;
        // Nothing the manifest says is used before its signature verifies.
        let trust = release::Trust::new(
            &settings.keys,
            settings.manifest_bytes,
            settings.program_bytes,
        )
        .map_err(anyhow::Error::new)?;
        let manifest = release::signed_manifest(&folder, &trust).map_err(anyhow::Error::new)?;
        get(
            &client,
            &format!("{base}/{}", manifest.program),
            &folder.join(&manifest.program),
            manifest.size,
        )
        .await
    })?;
    Ok(folder)
}

/// One file, at most `cap` bytes, written as it arrives.
async fn get(client: &reqwest::Client, url: &str, to: &Path, cap: u64) -> anyhow::Result<()> {
    use std::io::Write as _;
    let mut response = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("cannot fetch {url}"))?
        .error_for_status()?;
    anyhow::ensure!(
        response.content_length().is_none_or(|n| n <= cap),
        "{url} is larger than the settings allow"
    );
    let mut file = std::fs::File::create(to)?;
    let mut received = 0_u64;
    while let Some(chunk) = response.chunk().await? {
        received += chunk.len() as u64;
        anyhow::ensure!(received <= cap, "{url} is larger than the settings allow");
        file.write_all(&chunk)?;
    }
    file.sync_all()?;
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
