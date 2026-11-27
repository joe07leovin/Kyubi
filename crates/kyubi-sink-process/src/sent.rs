//! "What arrived" for an output that cannot read its target back: the last payloads it sent,
//! as sent, kept bounded in its own data folder for this log, newest first on reading.
use crate::Error;
use kyubi_adapter_contract::adapter_sink::ArrivedItem;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

const SETTINGS: &str = include_str!("../arrived.toml");
const FILE: &str = "arrived.jsonl";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    keep: NonZeroUsize,
}

/// The kept copies of what this output sent.
#[derive(Debug, Clone)]
pub struct Sent {
    path: PathBuf,
    keep: usize,
}

impl Sent {
    /// The copies kept in `folder` (the package's data folder for this log).
    ///
    /// # Errors
    /// The shipped settings do not read.
    pub fn in_folder(folder: &Path) -> Result<Self, Error> {
        let settings: Settings = toml::from_str(SETTINGS)
            .map_err(|e| Error::Detail(format!("arrived.toml does not read: {e}")))?;
        Ok(Self {
            path: folder.join(FILE),
            keep: settings.keep.get(),
        })
    }
    /// The copies in the package's data folder, or `None` where the host gave it none.
    ///
    /// # Errors
    /// The shipped settings do not read.
    pub fn from_env() -> Result<Option<Self>, Error> {
        std::env::var_os(kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV)
            .map(|folder| Self::in_folder(Path::new(&folder)))
            .transpose()
    }
    fn read_all(&self) -> Result<Vec<ArrivedItem>, Error> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => Ok(text
                .lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(Error::io(&self.path, e)),
        }
    }
    /// Keep a copy of what was confirmed sent; the oldest beyond `keep` go.
    ///
    /// # Errors
    /// The data folder cannot be written.
    pub fn record(&self, items: impl IntoIterator<Item = ArrivedItem>) -> Result<(), Error> {
        let mut all = self.read_all()?;
        all.extend(items);
        let start = all.len().saturating_sub(self.keep);
        let mut text = String::new();
        for item in &all[start..] {
            text.push_str(&serde_json::to_string(item).map_err(|_| Error::Protocol)?);
            text.push('\n');
        }
        kyubi_fs::save_private(&self.path, text.as_bytes()).map_err(|e| Error::io(&self.path, e))
    }
    /// The newest copies first, at most `limit`, after the page `after` names.
    ///
    /// # Errors
    /// The data folder cannot be read, or `after` is not a page this gave.
    pub fn read(
        &self,
        limit: NonZeroUsize,
        after: Option<String>,
    ) -> Result<(Vec<ArrivedItem>, Option<String>), Error> {
        let skip = match after {
            Some(token) => token
                .parse::<usize>()
                .map_err(|_| Error::Detail("not a page of what arrived".into()))?,
            None => 0,
        };
        let mut all = self.read_all()?;
        all.reverse();
        let page: Vec<ArrivedItem> = all.iter().skip(skip).take(limit.get()).cloned().collect();
        let next = (skip + page.len() < all.len()).then(|| (skip + page.len()).to_string());
        Ok((page, next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_bounded_newest_first_and_paged() {
        let dir = tempfile::tempdir().unwrap();
        let sent = Sent {
            path: dir.path().join(FILE),
            keep: 3,
        };
        sent.record((0..5).map(|i| ArrivedItem {
            place: "t".into(),
            text: i.to_string(),
        }))
        .unwrap();
        let (page, next) = sent.read(NonZeroUsize::new(2).unwrap(), None).unwrap();
        assert_eq!(
            page.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(),
            ["4", "3"]
        );
        let (rest, end) = sent.read(NonZeroUsize::new(2).unwrap(), next).unwrap();
        assert_eq!(
            rest.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(),
            ["2"]
        );
        assert!(end.is_none());
        assert!(sent.read(NonZeroUsize::MIN, Some("x".into())).is_err());
    }
}
