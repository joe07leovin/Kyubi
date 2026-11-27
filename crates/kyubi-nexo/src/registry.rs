//! Bounded transactional registry. Only the single owned blocking task accesses this connection.
use crate::{error::Error, settings::Settings};
use kyubi_engine_api::{LogName, Name, sites::Site};
use kyubi_wal::Storage;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Invitation {
    pub site: Name,
    pub expires_at: i64,
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Enrolment {
    pub log: LogName,
    pub site: Name,
    pub valid_from: u64,
    pub request: Vec<u8>,
    pub certificate: Option<Vec<u8>>,
    pub fingerprint: Option<String>,
    pub status: Site,
    pub active_refusal: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Decision {
    pub who: Name,
    pub at: i64,
    pub operation: String,
    pub subject: String,
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub(crate) struct State {
    pub invitations: BTreeMap<String, Invitation>,
    pub enrolments: BTreeMap<String, Enrolment>,
    pub decisions: Vec<Decision>,
    pub refusals: u64,
    pub last_refusal: Option<String>,
}
pub(crate) struct Registry {
    connection: Connection,
    _lock: Box<dyn kyubi_wal::LockGuard>,
    limit: usize,
}
impl Registry {
    pub fn open(settings: &Settings) -> Result<(Self, State), Error> {
        kyubi_fs::create_dir_durable(&settings.directory)?;
        kyubi_fs::private_directory(&settings.directory)?;
        let lock =
            kyubi_wal::OsStorage.lock_exclusive(&settings.directory.join("registry.lock"))?;
        let connection = Connection::open(settings.directory.join("registry.sqlite"))?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        connection.pragma_update(None, "journal_mode", "TRUNCATE")?;
        let page: i64 = connection.pragma_query_value(None, "page_size", |row| row.get(0))?;
        let maximum = i64::try_from(
            settings.database_bytes.get()
                / u64::try_from(page).map_err(|e| Error::Io(std::io::Error::other(e)))?,
        )
        .map_err(|e| Error::Io(std::io::Error::other(e)))?;
        if maximum == 0 {
            return Err(Error::Budget(
                "registry quota cannot hold one database page",
            ));
        }
        connection.pragma_update(None, "max_page_count", maximum)?;
        let actual: i64 =
            connection.pragma_query_value(None, "max_page_count", |row| row.get(0))?;
        if actual > maximum {
            return Err(Error::Budget(
                "existing registry exceeds the configured database quota",
            ));
        }
        connection.set_limit(
            rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
            i32::try_from(settings.registry_bytes.get())
                .map_err(|e| Error::Io(std::io::Error::other(e)))?,
        )?;
        connection.execute("CREATE TABLE IF NOT EXISTS registry (id INTEGER PRIMARY KEY CHECK(id=1), document BLOB NOT NULL)", [])?;
        let bytes: Option<Vec<u8>> = connection
            .query_row("SELECT document FROM registry WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()?;
        let state = match bytes {
            Some(bytes) => serde_json::from_slice(&bytes)?,
            None => State::default(),
        };
        Ok((
            Self {
                connection,
                _lock: lock,
                limit: settings.registry_bytes.get(),
            },
            state,
        ))
    }
    pub fn health(&self, directory: &std::path::Path) -> Result<(), Error> {
        if !std::fs::metadata(directory.join("registry.sqlite"))?.is_file() {
            return Err(Error::Refused("registry storage is unavailable"));
        }
        // A bounded read through the actual connection, without copying the registry BLOB.
        let _: i64 = self.connection.query_row(
            "SELECT length(document) FROM registry WHERE id=1",
            [],
            |row| row.get(0),
        )?;
        Ok(())
    }
    pub fn save(&mut self, state: &State) -> Result<(), Error> {
        let bytes = kyubi_process::encode_bounded(state, self.limit)?;
        self.connection.execute("INSERT INTO registry(id,document) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET document=excluded.document", [bytes])?;
        Ok(())
    }
}
