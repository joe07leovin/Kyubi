//! Native recovery of the existing v1 Python SQLite outbox. No WAL writer.
//! Blocking local I/O: callers must run this adapter outside UI/async workers.
use crate::{Submission, receipt::AcceptedReceipt};
use kyubi_adapter_contract::submission::{DeliveryKey, IdentityPart};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::{num::NonZeroUsize, path::Path, time::Duration};

/// Existing v1 page cardinality ceiling, shared with PageGate/Python producers.
const V1_PAGE_ITEMS: usize = 500;
/// Existing v1 checkpoint string encoding ceiling.
const V1_TOKEN_BYTES: usize = 8192;
/// Deployment budgets; lower budgets never evict retained state on recovery.
#[derive(Clone, Copy, serde::Deserialize)]
pub struct OutboxLimits {
    /// Scanned inputs per page, including duplicates.
    pub items: NonZeroUsize,
    /// Total retained submission bytes per page.
    pub bytes: NonZeroUsize,
    /// Maximum encoded durable receipt bytes per item.
    pub receipt_bytes: NonZeroUsize,
    /// Maximum main SQLite file bytes (journal space is additional).
    pub database_bytes: NonZeroUsize,
}
/// Redacted failures never expose source bodies, credentials or SQL.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum OutboxError {
    /// Another cooperative local process owns the instance.
    #[error("business outbox is already owned")]
    Busy,
    /// Storage failure, including a possibly ambiguous commit; inspect before retry.
    #[error("business outbox storage failed; inspect retained state before retrying")]
    Storage,
    /// Retained/configured data is malformed; no automatic repair or deletion.
    #[error("business outbox data or binding is invalid")]
    Invalid,
    /// Explicit budget exceeded; retained state stays intact.
    #[error("business outbox capacity exceeded")]
    Budget,
    /// Expected checkpoint or staged page changed.
    #[error("business outbox has an unfinished page or stale checkpoint")]
    Stale,
    /// Cursor advancement requires a complete page.
    #[error("business page is not fully acknowledged")]
    Incomplete,
    /// Immutable durable evidence changed.
    #[error("business receipt changed; reconciliation required")]
    Changed,
}
impl From<rusqlite::Error> for OutboxError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => {
                Self::Busy
            }
            _ => Self::Storage,
        }
    }
}
/// One exact retained request; deliberately no Debug implementation.
pub struct PendingSubmission {
    /// Validated identity/content pair, bound to body.
    pub key: DeliveryKey,
    /// Exact retained wire bytes; delivery must not reconstruct these.
    pub body: Vec<u8>,
}
/// Local single-owner outbox. The owner transaction matches the Python SDK.
/// Network/distributed filesystems and hostile direct DB writers are unsupported.
pub struct Outbox {
    db: Connection,
    // Keep alive until after db closes; DROP releases BEGIN EXCLUSIVE.
    _owner: Connection,
    scope: IdentityPart,
    instance: IdentityPart,
    limits: OutboxLimits,
}
fn open_db(path: &Path) -> Result<Connection, OutboxError> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::ZERO)?;
    db.pragma_update(None, "trusted_schema", false)?;
    Ok(db)
}
fn sql_size(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<usize> {
    let value: i64 = row.get(column)?;
    usize::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, value))
}
fn protected_file(path: &Path) -> Result<(), OutboxError> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| OutboxError::Storage)?;
    kyubi_fs::owner_only(path).map_err(|_| OutboxError::Storage)?;
    file.sync_all().map_err(|_| OutboxError::Storage)
}
impl Outbox {
    /// Open/recover without discarding pending data. Parent must be host-owned local storage.
    pub fn open(
        path: &Path,
        scope: &str,
        instance: &str,
        limits: OutboxLimits,
    ) -> Result<Self, OutboxError> {
        if !path.is_absolute()
            || limits.items.get() > V1_PAGE_ITEMS
            || limits.bytes.get() > i32::MAX as usize
            || limits.receipt_bytes.get() > limits.bytes.get()
        {
            return Err(OutboxError::Invalid);
        }
        let scope = IdentityPart::new(scope).map_err(|_| OutboxError::Invalid)?;
        let instance = IdentityPart::new(instance).map_err(|_| OutboxError::Invalid)?;
        let parent = path.parent().ok_or(OutboxError::Invalid)?;
        kyubi_fs::create_dir_durable(parent).map_err(|_| OutboxError::Storage)?;
        let mut owner_path = path.as_os_str().to_owned();
        owner_path.push(".owner");
        let owner_path = Path::new(&owner_path);
        protected_file(owner_path)?;
        let owner = open_db(owner_path)?;
        owner.execute_batch("BEGIN EXCLUSIVE")?;
        match std::fs::metadata(path) {
            Ok(metadata) if metadata.len() > limits.database_bytes.get() as u64 => {
                return Err(OutboxError::Budget);
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(OutboxError::Storage),
        }
        protected_file(path)?;
        kyubi_fs::sync_dir(parent).map_err(|_| OutboxError::Storage)?;
        let mut db = open_db(path)?;
        let journal: String = db.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        if !journal.eq_ignore_ascii_case("delete") {
            return Err(OutboxError::Invalid);
        }
        db.pragma_update(None, "synchronous", "FULL")?;
        let page_size = db.pragma_query_value(None, "page_size", |r| sql_size(r, 0))?;
        let max_pages = limits.database_bytes.get() / page_size;
        if max_pages == 0 {
            return Err(OutboxError::Budget);
        }
        db.pragma_update(
            None,
            "max_page_count",
            i64::try_from(max_pages).map_err(|_| OutboxError::Invalid)?,
        )?;
        // Bound SQLite row materialization as well as aggregate retained payloads.
        let row_limit =
            i32::try_from(limits.database_bytes.get()).map_err(|_| OutboxError::Invalid)?;
        db.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH, row_limit)?;
        let schema: usize = db.query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
            [],
            |r| sql_size(r, 0),
        )?;
        if schema == 0 {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(
                "CREATE TABLE binding(scope TEXT, instance TEXT, checkpoint TEXT NOT NULL);
                CREATE TABLE page(next_token TEXT NOT NULL);
                CREATE TABLE pending(ordinal INTEGER PRIMARY KEY, identity TEXT UNIQUE NOT NULL,
                    content TEXT NOT NULL, body BLOB NOT NULL, receipt TEXT);",
            )?;
            tx.execute(
                "INSERT INTO binding VALUES (?,?,?)",
                params![scope.as_str(), instance.as_str(), "null"],
            )?;
            tx.commit()?;
        }
        let value = Self {
            db,
            _owner: owner,
            scope,
            instance,
            limits,
        };
        value.validate_schema()?;
        value.validate_retained()?;
        Ok(value)
    }
    fn validate_schema(&self) -> Result<(), OutboxError> {
        // No triggers/views/extra application objects from an unrelated database.
        let mut stmt = self.db.prepare(
            "SELECT type,name FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY name",
        )?;
        let actual = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let expected: Vec<_> = ["binding", "page", "pending"]
            .into_iter()
            .map(|s| ("table".to_owned(), s.to_owned()))
            .collect();
        if actual != expected {
            return Err(OutboxError::Invalid);
        }
        for (sql, names) in [
            (
                "PRAGMA table_info(binding)",
                &["scope", "instance", "checkpoint"][..],
            ),
            ("PRAGMA table_info(page)", &["next_token"][..]),
            (
                "PRAGMA table_info(pending)",
                &["ordinal", "identity", "content", "body", "receipt"][..],
            ),
        ] {
            let mut stmt = self.db.prepare(sql)?;
            let actual = stmt
                .query_map([], |r| r.get::<_, String>(1))?
                .collect::<Result<Vec<_>, _>>()?;
            if actual != names {
                return Err(OutboxError::Invalid);
            }
        }
        let check: String = self
            .db
            .query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        if check != "ok" {
            return Err(OutboxError::Invalid);
        }
        Ok(())
    }
    fn token(text: &str) -> Result<Option<String>, OutboxError> {
        // JSON escaping can expand every byte to six characters.
        const JSON_ESCAPE_FACTOR: usize = 6;
        const JSON_QUOTES: usize = 2;
        if text.len() > V1_TOKEN_BYTES * JSON_ESCAPE_FACTOR + JSON_QUOTES {
            return Err(OutboxError::Budget);
        }
        let value: Option<String> = serde_json::from_str(text).map_err(|_| OutboxError::Invalid)?;
        if value
            .as_ref()
            .is_some_and(|v| v.is_empty() || v.len() > V1_TOKEN_BYTES)
        {
            return Err(OutboxError::Invalid);
        }
        Ok(value)
    }
    /// Current fully accepted cursor, never the staged page's next cursor.
    pub fn checkpoint(&self) -> Result<Option<String>, OutboxError> {
        let value: String = self
            .db
            .query_row("SELECT checkpoint FROM binding", [], |r| r.get(0))?;
        Self::token(&value)
    }
    /// Whether recovery must finish a page before any new poll.
    pub fn has_page(&self) -> Result<bool, OutboxError> {
        let count: usize = self
            .db
            .query_row("SELECT COUNT(*) FROM page", [], |r| sql_size(r, 0))?;
        if count > 1 {
            return Err(OutboxError::Invalid);
        }
        Ok(count == 1)
    }
    fn submission(&self, body: &[u8]) -> Result<(Submission, DeliveryKey), OutboxError> {
        let value = crate::decode(body).map_err(|_| OutboxError::Invalid)?;
        if value.identity.scope != self.scope || value.identity.instance != self.instance {
            return Err(OutboxError::Invalid);
        }
        let key = DeliveryKey {
            identity: value.identity.digest(),
            content: value.content_digest,
        };
        Ok((value, key))
    }
    fn validate_retained(&self) -> Result<(), OutboxError> {
        let count: usize = self
            .db
            .query_row("SELECT COUNT(*) FROM binding", [], |r| sql_size(r, 0))?;
        if count != 1 {
            return Err(OutboxError::Invalid);
        }
        let binding: (String, String) =
            self.db
                .query_row("SELECT scope,instance FROM binding", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
        if binding != (self.scope.as_str().into(), self.instance.as_str().into()) {
            return Err(OutboxError::Invalid);
        }
        self.checkpoint()?;
        let page: Option<String> = self
            .db
            .query_row("SELECT next_token FROM page", [], |r| r.get(0))
            .optional()?;
        if let Some(token) = page {
            Self::token(&token)?;
        }
        let (count, bytes, body_max, receipt_max) = self.db.query_row("SELECT COUNT(*),COALESCE(SUM(LENGTH(body)),0),COALESCE(MAX(LENGTH(body)),0),COALESCE(MAX(LENGTH(CAST(receipt AS BLOB))),0) FROM pending", [], |r| Ok((sql_size(r,0)?,sql_size(r,1)?,sql_size(r,2)?,sql_size(r,3)?)))?;
        if count > self.limits.items.get()
            || bytes > self.limits.bytes.get()
            || body_max > crate::MAX_BODY_BYTES
            || receipt_max > self.limits.receipt_bytes.get()
        {
            return Err(OutboxError::Budget);
        }
        if !self.has_page()? && count != 0 {
            return Err(OutboxError::Invalid);
        }
        let mut stmt = self.db.prepare(
            "SELECT ordinal,identity,content,body,receipt FROM pending ORDER BY ordinal",
        )?;
        let mut rows = stmt.query([])?;
        let mut expected = 0usize;
        let mut identities = std::collections::HashSet::new();
        while let Some(row) = rows.next()? {
            let ordinal = sql_size(row, 0)?;
            let identity: String = row.get(1)?;
            let content: String = row.get(2)?;
            let body: Vec<u8> = row.get(3)?;
            let receipt: Option<String> = row.get(4)?;
            let (_, key) = self.submission(&body)?;
            if !identities.insert(key.identity)
                || ordinal != expected
                || identity != key.identity.to_string()
                || content != key.content.to_string()
            {
                return Err(OutboxError::Invalid);
            }
            if let Some(receipt) = receipt {
                AcceptedReceipt::decode(receipt.as_bytes(), key, self.limits.receipt_bytes)
                    .map_err(|_| OutboxError::Invalid)?;
            }
            expected += 1;
        }
        Ok(())
    }
    /// Atomically retain a bounded whole page. Inputs are exact wire bytes.
    pub fn stage<'a>(
        &mut self,
        bodies: impl IntoIterator<Item = &'a [u8]>,
        expected_checkpoint: Option<&str>,
        next_token: Option<&str>,
    ) -> Result<(), OutboxError> {
        let token = serde_json::to_string(&next_token).map_err(|_| OutboxError::Invalid)?;
        Self::token(&token)?;
        let mut values: Vec<(DeliveryKey, Vec<u8>)> = Vec::new();
        let mut bytes = 0usize;
        for (scanned, body) in bodies.into_iter().enumerate() {
            if scanned >= self.limits.items.get() || body.len() > self.limits.bytes.get() {
                return Err(OutboxError::Budget);
            }
            let (_, key) = self.submission(body)?;
            if let Some((old, _)) = values.iter().find(|(old, _)| old.identity == key.identity) {
                if old.content != key.content {
                    return Err(OutboxError::Invalid);
                }
                continue;
            }
            if body.len() > self.limits.bytes.get().saturating_sub(bytes) {
                return Err(OutboxError::Budget);
            }
            bytes += body.len();
            values.push((key, body.to_vec()));
        }
        if self.has_page()? || self.checkpoint()?.as_deref() != expected_checkpoint {
            return Err(OutboxError::Stale);
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO page VALUES (?)", params![token])?;
        for (ordinal, (key, body)) in values.into_iter().enumerate() {
            tx.execute(
                "INSERT INTO pending(ordinal,identity,content,body) VALUES (?,?,?,?)",
                params![
                    i64::try_from(ordinal).map_err(|_| OutboxError::Budget)?,
                    key.identity.to_string(),
                    key.content.to_string(),
                    body
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    /// Read one bounded exact body. ACKed rows are never redelivered.
    pub fn next_pending(&self) -> Result<Option<PendingSubmission>, OutboxError> {
        let row: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT body FROM pending WHERE receipt IS NULL ORDER BY ordinal LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        row.map(|body| {
            if body.len() > self.limits.bytes.get() {
                return Err(OutboxError::Budget);
            }
            let (_, key) = self.submission(&body)?;
            Ok(PendingSubmission { key, body })
        })
        .transpose()
    }
    /// Persist only a caller-authenticated ingress receipt for a retained key.
    /// Receipt shape alone is not a durability attestation or plugin permission.
    pub fn acknowledge(&mut self, key: DeliveryKey, body: &[u8]) -> Result<(), OutboxError> {
        let receipt = AcceptedReceipt::decode(body, key, self.limits.receipt_bytes)
            .map_err(|_| OutboxError::Invalid)?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT content,receipt FROM pending WHERE identity=?",
                params![key.identity.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (content, old) = old.ok_or(OutboxError::Invalid)?;
        if content != key.content.to_string() {
            return Err(OutboxError::Invalid);
        }
        if let Some(old) = old {
            let previous = AcceptedReceipt::decode(old.as_bytes(), key, self.limits.receipt_bytes)
                .map_err(|_| OutboxError::Invalid)?;
            receipt
                .check_repeat(&previous)
                .map_err(|_| OutboxError::Changed)?;
        } else {
            // Sorted compact object encoding matches the existing Python writer.
            let value: serde_json::Value =
                serde_json::from_slice(body).map_err(|_| OutboxError::Invalid)?;
            let encoded = serde_json::to_string(&value).map_err(|_| OutboxError::Invalid)?;
            tx.execute(
                "UPDATE pending SET receipt=? WHERE identity=?",
                params![encoded, key.identity.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    /// Advance cursor and clear a fully ACKed page in one transaction.
    pub fn finish(&mut self) -> Result<(), OutboxError> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let count: usize = tx.query_row("SELECT COUNT(*) FROM page", [], |r| sql_size(r, 0))?;
        let remaining: usize = tx.query_row(
            "SELECT COUNT(*) FROM pending WHERE receipt IS NULL",
            [],
            |r| sql_size(r, 0),
        )?;
        if count != 1 || remaining != 0 {
            return Err(OutboxError::Incomplete);
        }
        tx.execute(
            "UPDATE binding SET checkpoint=(SELECT next_token FROM page)",
            [],
        )?;
        tx.execute("DELETE FROM pending", [])?;
        tx.execute("DELETE FROM page", [])?;
        tx.commit()?;
        Ok(())
    }
}
