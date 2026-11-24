//! Owned directory continuation: every entry consumes work, including invalid names.
//! No filename collection or prefix-only rescan; the owner keeps this cursor between turns.
use kyubi_documents::Kind;
use std::{
    fs::{DirEntry, ReadDir},
    io,
    path::PathBuf,
};

pub(super) struct Root {
    pub path: PathBuf,
    pub kind: Option<Kind>,
}

pub(super) struct Found {
    pub entry: DirEntry,
    pub kind: Option<Kind>,
}

pub(super) struct Cursor {
    roots: Vec<Root>,
    root: usize,
    entries: Option<ReadDir>,
    boundary: bool,
}

impl Cursor {
    pub fn new(roots: Vec<Root>) -> Self {
        Self {
            roots,
            root: 0,
            entries: None,
            boundary: false,
        }
    }

    /// `None` is a work boundary or a completed cycle, never permission to restart
    /// the prefix in this turn. The next turn resumes the same owned iterator.
    pub fn next(&mut self, work: &mut usize) -> Option<io::Result<Found>> {
        if self.boundary {
            self.boundary = false;
            return None;
        }
        if self.roots.is_empty() {
            return None;
        }
        while *work > 0 {
            if self.entries.is_none() {
                match std::fs::read_dir(&self.roots[self.root].path) {
                    Ok(entries) => self.entries = Some(entries),
                    Err(error) => {
                        // A failed open is work too, including missing directories.
                        *work -= 1;
                        let complete = self.advance();
                        if error.kind() != io::ErrorKind::NotFound {
                            self.boundary = complete;
                            return Some(Err(error));
                        }
                        if complete {
                            return None;
                        }
                        continue;
                    }
                }
            }
            *work -= 1;
            match self.entries.as_mut().and_then(Iterator::next) {
                Some(Ok(entry)) => {
                    return Some(Ok(Found {
                        entry,
                        kind: self.roots[self.root].kind,
                    }));
                }
                Some(Err(error)) => {
                    self.boundary = self.advance();
                    return Some(Err(error));
                }
                None => {
                    if self.advance() {
                        return None;
                    }
                }
            }
        }
        None
    }

    fn advance(&mut self) -> bool {
        self.entries = None;
        self.root += 1;
        if self.root == self.roots.len() {
            self.root = 0;
            true
        } else {
            false
        }
    }
}

type Candidate = Result<(super::PendingUpload, Option<PathBuf>), (String, String)>;
pub(super) struct Scanner {
    cursor: Cursor,
    pending: Option<Found>,
    work: usize,
    bytes: usize,
    uploads: PathBuf,
    ask: Option<crate::ask_setup::Settings>,
}
impl Scanner {
    pub fn new(
        config: &std::path::Path,
        folder: &std::path::Path,
        state: &std::path::Path,
        settings: &kyubi_documents::Settings,
    ) -> Self {
        let uploads = state.join("uploads");
        let mut roots = super::FOLDERS
            .iter()
            .map(|(name, kind)| Root {
                path: folder.join(name),
                kind: Some(*kind),
            })
            .collect::<Vec<_>>();
        roots.push(Root {
            path: uploads.clone(),
            kind: None,
        });
        Self {
            cursor: Cursor::new(roots),
            pending: None,
            work: settings.scan_entries.get(),
            bytes: settings.scan_bytes.get(),
            uploads,
            ask: crate::ask_setup::Settings::load(config).ok(),
        }
    }
    pub fn turn(&mut self, settings: &kyubi_documents::Settings) {
        self.work = settings.scan_entries.get();
        self.bytes = settings.scan_bytes.get();
    }
    pub fn next(
        &mut self,
        settings: &kyubi_documents::Settings,
        store: &kyubi_documents::store::Store,
        config: &std::path::Path,
        at_ms: i64,
    ) -> Option<Candidate> {
        while self.work > 0 && self.bytes > 0 {
            let found = match self.pending.take() {
                Some(found) => {
                    self.work -= 1;
                    found
                }
                None => match self.cursor.next(&mut self.work)? {
                    Ok(found) => found,
                    Err(error) => return Some(Err(("documents".into(), error.to_string()))),
                },
            };
            let before = self.bytes;
            let path = found.entry.path();
            let name = found.entry.file_name().to_string_lossy().into_owned();
            if !found.entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            let mut legacy = None;
            let mut digest = None;
            let mut stored = false;
            let mut label = name.clone();
            if found.kind.is_none() {
                if self.ask.is_none() {
                    return Some(Err((
                        label,
                        "attachment metadata policy is unavailable".into(),
                    )));
                }
                let word = name.strip_suffix(".json").unwrap_or(&name);
                // SHA-256 hexadecimal width is a content-address format invariant.
                if word.len() != kyubi_core::Hash32::from_bytes([0; 32]).to_string().len()
                    || !word.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    continue;
                }
                digest = Some(word.to_ascii_lowercase());
                stored = name.ends_with(".json");
                if stored && !store.has(word) && self.uploads.join(word).is_file() {
                    continue;
                }
                // Reserve the declared metadata allowance before opening it. A failed read
                // also consumes that allowance, rather than escaping the aggregate budget.
                let allowance = self
                    .ask
                    .as_ref()
                    .map_or(0, |ask| ask.uploads.metadata_bytes.get());
                if allowance > self.bytes && self.bytes != settings.scan_bytes.get() {
                    self.pending = Some(found);
                    return None;
                }
                let allowance = allowance.min(self.bytes);
                self.bytes -= allowance;
                if let Some(ask) = &self.ask {
                    let legacy_metadata = match crate::ask_setup::upload_name_bounded(
                        &self.uploads,
                        &ask.uploads,
                        word,
                        allowance,
                    ) {
                        Ok((Some(value), read)) => {
                            label = value;
                            self.bytes += allowance.saturating_sub(read);
                            false
                        }
                        Ok((None, read)) => {
                            self.bytes += allowance.saturating_sub(read);
                            if stored {
                                return Some(Err((label, "attachment metadata: not found".into())));
                            }
                            true
                        }
                        Err(_) if !stored => true,
                        Err(error) => {
                            return Some(Err((label, format!("attachment metadata: {error}"))));
                        }
                    };
                    if legacy_metadata {
                        // Preserve the original JSONL reader's per-file ceiling while
                        // charging it to this turn's aggregate allowance.
                        let legacy_allowance = settings.document_bytes.min(self.bytes);
                        if let Some(limit) = std::num::NonZeroUsize::new(legacy_allowance) {
                            match kyubi_fs::read_bounded(&self.uploads.join("index.jsonl"), limit) {
                                Ok(bytes) => {
                                    self.bytes -= bytes.len();
                                    for line in bytes.split(|b| *b == b'\n') {
                                        if let Ok(entry) =
                                            serde_json::from_slice::<super::Attached>(line)
                                            && entry.digest.eq_ignore_ascii_case(word)
                                            && super::plain_name(
                                                &entry.name,
                                                settings.name_bytes.get(),
                                            )
                                        {
                                            label = entry.name;
                                        }
                                    }
                                }
                                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                                Err(error) => {
                                    self.bytes -= legacy_allowance;
                                    return Some(Err((
                                        label,
                                        format!("attachment metadata: {error}"),
                                    )));
                                }
                            }
                        } else {
                            if before == settings.scan_bytes.get() {
                                return Some(Err((
                                    label,
                                    "scan_bytes cannot admit attachment metadata".into(),
                                )));
                            }
                            self.pending = Some(found);
                            return None;
                        }
                    }
                }
                if !stored {
                    legacy = Some(path.clone());
                }
            } else if name.starts_with('.') {
                continue;
            }
            if found.kind.is_none() && !super::plain_name(&label, settings.name_bytes.get()) {
                return Some(Err((
                    label,
                    "attachment name is not a plain filename".into(),
                )));
            }
            let length = if stored {
                // Its decoded size is not known yet. The store's bounded reader enforces
                // the remaining allowance; do not refuse a small object just because its
                // per-file ceiling is larger than this turn's budget.
                0
            } else {
                match found.entry.metadata() {
                    Ok(metadata) => usize::try_from(metadata.len()).unwrap_or(usize::MAX),
                    Err(error) => return Some(Err((label, error.to_string()))),
                }
            };
            if length > settings.document_bytes {
                return Some(Err((label, "document_bytes exceeded".into())));
            }
            if length > self.bytes {
                if before != settings.scan_bytes.get() {
                    self.pending = Some(found);
                    return None;
                }
                return Some(Err((label, "scan_bytes cannot admit this document".into())));
            }
            let allowance = self.bytes.min(settings.document_bytes);
            let Some(limit) = std::num::NonZeroUsize::new(allowance) else {
                self.pending = Some(found);
                return None;
            };
            let bytes = if stored {
                let Some(ring) = super::ring(config) else {
                    return Some(Err((label, "document data keys unavailable".into())));
                };
                store
                    .get_bounded(&ring, digest.as_deref().unwrap_or_default(), limit)
                    .map(|bytes| bytes.to_vec())
                    .map_err(|error| error.to_string())
            } else {
                kyubi_fs::read_bounded(&path, limit).map_err(|error| error.to_string())
            };
            let bytes = match bytes {
                Ok(bytes) => {
                    self.bytes -= bytes.len();
                    bytes
                }
                Err(error) => {
                    self.bytes -= allowance;
                    if stored
                        && before != settings.scan_bytes.get()
                        && allowance < settings.document_bytes
                    {
                        self.pending = Some(found);
                        return None;
                    }
                    return Some(Err((label, error)));
                }
            };
            if digest
                .as_ref()
                .is_some_and(|expected| kyubi_documents::version(&bytes) != *expected)
            {
                return Some(Err((label, "its bytes do not match its digest".into())));
            }
            let kind = found
                .kind
                .or_else(|| kyubi_documents::filing::guess_kind(&label, &bytes));
            let Some(kind) = kind else {
                return Some(Err((label, "no reader for this kind of file".into())));
            };
            return Some(Ok((
                super::PendingUpload {
                    name: label,
                    kind,
                    from: None,
                    content: bytes,
                    at_ms,
                },
                legacy,
            )));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn tiny_turns_reach_every_entry_without_collecting_or_starving_later_roots() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let last = dir.path().join("last");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&last).unwrap();
        for n in 0..100 {
            std::fs::write(first.join(format!(".{n}")), b"invalid candidate").unwrap();
        }
        std::fs::write(last.join("manual.txt"), b"P-101 maintenance").unwrap();
        let mut cursor = Cursor::new(vec![
            Root {
                path: first,
                kind: Some(Kind::Logbook),
            },
            Root {
                path: dir.path().join("missing"),
                kind: None,
            },
            Root {
                path: last,
                kind: Some(Kind::Logbook),
            },
        ]);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..120 {
            let mut work = 2;
            let mut entries = 0;
            while let Some(found) = cursor.next(&mut work) {
                let found = found.unwrap();
                seen.insert(found.entry.file_name());
                entries += 1;
            }
            assert!(entries <= 2);
            if seen.len() == 101 {
                break;
            }
        }
        assert_eq!(seen.len(), 101);
        assert!(seen.contains(std::ffi::OsStr::new("manual.txt")));
    }
}
