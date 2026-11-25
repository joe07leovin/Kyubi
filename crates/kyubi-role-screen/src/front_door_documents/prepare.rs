//! CPU preparation without an owner/read-side lock or any publication side effect.
use super::{PendingUpload, Shared};
use kyubi_documents::{DocumentRecord, Documents, Refused, Settings, index};
use kyubi_engine_api as api;
use std::sync::RwLock;

pub(super) struct Ready {
    pub upload: PendingUpload,
    pub version: String,
    pub records: Vec<DocumentRecord>,
    pub index: Option<index::Prepared>,
}

pub(super) enum Error {
    State,
    Receipts,
    Document(Refused),
}
impl Error {
    pub fn api(&self) -> api::Error {
        match self {
            Self::State => api::Error::Unavailable,
            Self::Receipts => api::Error::Budget,
            Self::Document(_) => api::Error::InvalidRequest,
        }
    }
    pub fn reason(&self) -> &str {
        match self {
            Self::State => "document read side is unavailable",
            Self::Receipts => {
                "sealed receipt catalogue exceeds store_versions; raise its policy before admitting unknown versions"
            }
            Self::Document(why) => &why.0,
        }
    }
}

pub(super) fn prepare(
    shared: &RwLock<Shared>,
    settings: &Settings,
    upload: PendingUpload,
) -> Result<Ready, Error> {
    if upload
        .from
        .as_ref()
        .is_some_and(|hint| hint.len() > settings.hint_bytes.get())
    {
        return Err(Error::Document(Refused(
            "filing hint exceeds hint_bytes".into(),
        )));
    }
    let version = kyubi_documents::version(&upload.content);
    let (known, room) = {
        let read = shared.read().map_err(|_| Error::State)?;
        if !read.receipts.admits(&version) {
            return Err(Error::Receipts);
        }
        (read.receipts.has(&version), read.index.room())
    };
    // The real readers and embedder run after the short history observation has ended.
    // An owner can publish a decision while a large document is still being prepared.
    let (records, prepared) = if known {
        (Vec::new(), None)
    } else {
        // Workbooks and PLC programs are read in a confined child (main's sandboxed reader).
        let records = Documents::prepare_with(
            &upload.name,
            upload.kind,
            &upload.content,
            settings,
            upload.at_ms,
            super::read_document,
        )
        .map_err(Error::Document)?;
        let passages =
            index::passages(upload.kind, &upload.content, settings).map_err(Error::Document)?;
        let prepared =
            index::Prepared::build(settings, &version, &passages, room).map_err(Error::Document)?;
        (records, Some(prepared))
    };
    Ok(Ready {
        upload,
        version,
        records,
        index: prepared,
    })
}
