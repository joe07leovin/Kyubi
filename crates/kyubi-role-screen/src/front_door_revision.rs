//! Capture the inputs that identify a mapping review before preparing its views.
use super::{Prepared, prepare};
use anyhow::{Context as _, ensure};
use kyubi_collector::{mapping_bundle, mapping_commit, workspace};
use kyubi_engine_api::Digest;
use sha2::{Digest as _, Sha256};
use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

pub(super) struct Capture {
    limit: NonZeroUsize,
    config: String,
    store: PathBuf,
    bundle: mapping_bundle::Bundle,
    legacy: Option<Vec<u8>>,
}

fn part(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_be_bytes());
    hash.update(value);
}

fn finish(hash: Sha256) -> Digest {
    Digest(kyubi_core::Hash32::from_bytes(hash.finalize().into()))
}

impl Capture {
    pub(super) fn open(config: &Path) -> anyhow::Result<Self> {
        let limit = kyubi_collector::settings::bootstrap()
            .runtime
            .runtime_input_max_bytes;
        let text = String::from_utf8(kyubi_fs::read_bounded(config, limit)?)?;
        let channels = kyubi_collector::channels::Channels::parse(&text)?;
        let store = kyubi_collector::state::store_for_channels(&channels);
        let bundle = mapping_bundle::current(&store)?;
        // Only the pre-bundle layout permits an in-place edit. Read its bytes once;
        // length and modification time cannot identify the contents.
        let legacy = if bundle.mapping == store {
            match kyubi_fs::read_bounded(&store, limit) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e.into()),
            }
        } else {
            None
        };
        Ok(Self {
            limit,
            config: text,
            store,
            bundle,
            legacy,
        })
    }

    pub(super) fn identity(&self, folders: &[PathBuf]) -> anyhow::Result<Digest> {
        let mut hash = Sha256::new();
        part(
            &mut hash,
            self.bundle.mapping.as_os_str().as_encoded_bytes(),
        );
        hash.update([u8::from(self.legacy.is_some())]);
        if let Some(bytes) = &self.legacy {
            part(&mut hash, bytes);
        }
        part(&mut hash, self.config.as_bytes());
        for folder in folders {
            part(&mut hash, folder.as_os_str().as_encoded_bytes());
            if !folder.try_exists()? {
                continue;
            }
            let files = kyubi_context::pack_files::files(
                folder,
                &["toml", "yaml", "yml"],
                self.limit,
                self.limit,
                "context pack",
            )
            .map_err(anyhow::Error::msg)?;
            for (file, bytes) in files {
                part(&mut hash, file.as_os_str().as_encoded_bytes());
                part(&mut hash, &bytes);
            }
        }
        Ok(finish(hash))
    }

    pub(super) fn build(
        self,
        config: &Path,
        demo: bool,
        previous_folders: &[PathBuf],
        mut identity: Digest,
        said: &crate::front_door_documents::Said,
        words: &kyubi_collector::site_language::SiteWordsCache,
    ) -> anyhow::Result<Prepared> {
        let captured;
        let bytes = if self.bundle.mapping == self.store {
            self.legacy.as_deref()
        } else {
            captured = kyubi_fs::read_bounded(&self.bundle.mapping, self.limit)
                .context("cannot read the stored mapping")?;
            Some(captured.as_slice())
        };
        let base = bytes.map_or_else(|| "none".to_owned(), mapping_commit::digest_of);
        let bytes = bytes.unwrap_or_default();
        let load = || {
            workspace::channels_for_mapping(
                config,
                &self.config,
                &self.store,
                &self.bundle,
                bytes,
                self.limit,
            )
        };
        let (mut channels, mut revision) = load()?;
        let folders = channels.pack_folders(config);
        if folders != previous_folders {
            identity = self.identity(&folders)?;
            (channels, revision) = load()?;
        }
        ensure!(
            channels.pack_folders(config) == folders
                && self.identity(&folders)? == identity
                && mapping_bundle::current(&self.store)? == self.bundle,
            "site context changed while preparing the mapping"
        );
        let mut view = Sha256::new();
        part(&mut view, identity.0.as_bytes());
        part(&mut view, base.as_bytes());
        if let Some(revision) = revision {
            part(&mut view, revision.as_bytes());
        }
        // A view made on what one set of documents says exists is refused on another. A
        // plant whose documents say nothing keeps the digest it had before.
        if !said.declared.is_empty() || !said.matched.is_empty() {
            part(&mut view, &super::declared::digest(said));
        }
        prepare(
            config,
            demo,
            channels,
            bytes,
            base,
            (identity, finish(view)),
            said,
            words,
        )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::fs;

    #[test]
    fn dictionary_content_changes_with_the_same_length_and_mtime_invalidate_reviews() {
        let site = tempfile::tempdir().unwrap();
        let config = site.path().join("channels.toml");
        fs::write(
            &config,
            format!(
                "[edge]\nid='test'\nstate_dir={:?}\n",
                site.path().join("state")
            ),
        )
        .unwrap();
        let folder = site.path().join("dictionary");
        fs::create_dir(&folder).unwrap();
        let pack = folder.join("terms.toml");
        fs::write(&pack, "meaning='pump'").unwrap();
        let modified = fs::metadata(&pack).unwrap().modified().unwrap();
        let capture = Capture::open(&config).unwrap();
        let folders = [folder];
        let before = capture.identity(&folders).unwrap();
        fs::write(&pack, "meaning='tank'").unwrap();
        fs::File::options()
            .write(true)
            .open(pack)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_ne!(capture.identity(&folders).unwrap(), before);
    }

    #[test]
    fn oversized_named_mapping_is_refused_before_csv_decode() {
        let site = tempfile::tempdir().unwrap();
        let store = site.path().join("mapping.csv");
        let bundle = mapping_bundle::Bundle {
            mapping: site.path().join("0001/mapping.csv"),
            rules: site.path().join("0001/rules.csv"),
        };
        fs::create_dir(bundle.mapping.parent().unwrap()).unwrap();
        fs::write(&bundle.mapping, b"tiny").unwrap();
        let capture = Capture {
            limit: NonZeroUsize::MIN,
            config: String::new(),
            store,
            bundle,
            legacy: None,
        };
        let identity = capture.identity(&[]).unwrap();
        let error = capture
            .build(
                &site.path().join("channels.toml"),
                false,
                &[],
                identity,
                &crate::front_door_documents::Said::default(),
                &kyubi_collector::site_language::SiteWordsCache::default(),
            )
            .err()
            .unwrap();
        assert!(
            error.to_string().contains("cannot read the stored mapping"),
            "{error:#}"
        );
    }
}
