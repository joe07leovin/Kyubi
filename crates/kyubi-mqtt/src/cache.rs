//! Bounded incremental restart evidence. Transactions precede destination acknowledgements.
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_sink_process::Error;
use rusqlite::{Connection, params};
use std::{collections::BTreeMap, path::Path};
pub(crate) struct Cache {
    path: std::path::PathBuf,
    connection: Connection,
    records: usize,
}
impl Cache {
    pub(crate) fn open(
        path: &Path,
        log: &LogId,
        records: usize,
        bytes: u64,
    ) -> Result<Self, Error> {
        let connection = Connection::open(path).map_err(|error| Error::io(path, error))?;
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(|error| Error::io(path, error))?;
        let page_size: i64 = connection
            .pragma_query_value(None, "page_size", |row| row.get(0))
            .map_err(|error| Error::io(path, error))?;
        let pages = i64::try_from(bytes)
            .map_err(|_| Error::Protocol)?
            .checked_div(page_size)
            .filter(|n| *n > 0)
            .ok_or(Error::Protocol)?;
        let actual: i64 = connection
            .pragma_query_value(None, "page_count", |row| row.get(0))
            .map_err(|error| Error::io(path, error))?;
        if actual > pages {
            return Err(Error::Protocol);
        }
        connection
            .pragma_update(None, "max_page_count", pages)
            .map_err(|error| Error::io(path, error))?;
        connection
            .set_limit(
                rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
                i32::try_from(bytes).map_err(|_| Error::Protocol)?,
            )
            .map_err(|_| Error::Protocol)?;
        connection.execute_batch("CREATE TABLE IF NOT EXISTS identity (log TEXT PRIMARY KEY); CREATE TABLE IF NOT EXISTS evidence (seq BLOB PRIMARY KEY, encoded BLOB NOT NULL);").map_err(|error| Error::io(path, error))?;
        connection
            .execute(
                "INSERT INTO identity (log) SELECT ?1 WHERE NOT EXISTS (SELECT 1 FROM identity)",
                [log.to_string()],
            )
            .map_err(|error| Error::io(path, error))?;
        let identity: String = connection
            .query_row("SELECT log FROM identity", [], |row| row.get(0))
            .map_err(|error| Error::io(path, error))?;
        if identity != log.to_string() {
            return Err(Error::Protocol);
        }
        let count: i64 = connection
            .query_row("SELECT count(*) FROM evidence", [], |row| row.get(0))
            .map_err(|error| Error::io(path, error))?;
        if count > i64::try_from(records).map_err(|_| Error::Protocol)? {
            return Err(Error::Protocol);
        }
        Ok(Self {
            path: path.to_owned(),
            connection,
            records,
        })
    }
    pub(crate) fn load(&self) -> Result<BTreeMap<SeqId, Envelope>, Error> {
        let mut statement = self
            .connection
            .prepare("SELECT seq,encoded FROM evidence ORDER BY seq")
            .map_err(|error| Error::io(&self.path, error))?;
        let mut rows = statement
            .query([])
            .map_err(|error| Error::io(&self.path, error))?;
        let mut entries = BTreeMap::new();
        while let Some(row) = rows.next().map_err(|error| Error::io(&self.path, error))? {
            let key: Vec<u8> = row.get(0).map_err(|error| Error::io(&self.path, error))?;
            let bytes: Vec<u8> = row.get(1).map_err(|error| Error::io(&self.path, error))?;
            let envelope = Envelope::from_wire(&bytes).map_err(|_| Error::Protocol)?;
            if key != envelope.id().get().to_be_bytes()
                || entries.insert(envelope.id(), envelope).is_some()
            {
                return Err(Error::Protocol);
            }
        }
        Ok(entries)
    }
    pub(crate) fn stage(&mut self, envelopes: &[Envelope]) -> Result<(), Error> {
        let transaction = self
            .connection
            .transaction()
            .map_err(|error| Error::io(&self.path, error))?;
        {
            let mut statement=transaction.prepare_cached("INSERT INTO evidence (seq,encoded) VALUES (?1,?2) ON CONFLICT(seq) DO UPDATE SET encoded=excluded.encoded WHERE evidence.encoded=excluded.encoded").map_err(|error| Error::io(&self.path, error))?;
            for envelope in envelopes {
                let count = statement
                    .execute(params![
                        envelope.id().get().to_be_bytes().as_slice(),
                        envelope.to_wire()
                    ])
                    .map_err(|error| Error::io(&self.path, error))?;
                if count != 1 {
                    return Err(Error::Protocol);
                }
            }
        }
        let count: i64 = transaction
            .query_row("SELECT count(*) FROM evidence", [], |row| row.get(0))
            .map_err(|error| Error::io(&self.path, error))?;
        if count > i64::try_from(self.records).map_err(|_| Error::Protocol)? {
            return Err(Error::Protocol);
        }
        transaction
            .commit()
            .map_err(|error| Error::io(&self.path, error))
    }
    pub(crate) fn remove(&mut self, sequences: &[SeqId]) -> Result<(), Error> {
        let transaction = self
            .connection
            .transaction()
            .map_err(|error| Error::io(&self.path, error))?;
        {
            let mut statement = transaction
                .prepare_cached("DELETE FROM evidence WHERE seq=?1")
                .map_err(|error| Error::io(&self.path, error))?;
            for sequence in sequences {
                statement
                    .execute([sequence.get().to_be_bytes().as_slice()])
                    .map_err(|error| Error::io(&self.path, error))?;
            }
        }
        transaction
            .commit()
            .map_err(|error| Error::io(&self.path, error))
    }
}
