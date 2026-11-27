//! SQLite adapter for immutable desired runtime policies. No vendor/UI logic.
use kyubi_adapter_contract::configuration::*;
use kyubi_core::{ActorId, Hash32, TimestampMs};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};

const SCHEMA_VERSION: i64 = 1;
const MAX_SNAPSHOT_BYTES: usize = 64 * 1024;
const DEFAULTS: &str = include_str!("../../../config/runtime-defaults.toml");
pub mod appearance;
pub mod document;
pub mod gateway;
pub mod input;
pub mod installed_sources;
pub mod packages;
pub mod setup;
pub mod workspace_snapshot;

pub(crate) fn decode_policy(body: &[u8]) -> Result<ConfigurationPolicy, ConfigurationError> {
    match serde_json::from_slice::<ConfigurationPolicy>(body) {
        Ok(policy) => {
            policy.validate()?;
            Ok(policy)
        }
        Err(_) => carried(body).map(|carried| carried.policy),
    }
}
/// A revision an earlier version wrote, read in this version's layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Carried {
    /// Every stored value this version still names, the shipped default for the rest.
    pub policy: ConfigurationPolicy,
    /// Settings this version has and the stored revision did not: they took the default.
    pub added: Vec<String>,
    /// Settings the stored revision had and this version no longer has.
    pub dropped: Vec<String>,
}
/// Carries a stored revision of an earlier layout into the current one, so an upgrade keeps a
/// site's settings: each stored value whose setting still exists is kept, a setting the old
/// layout did not have takes the shipped default, a setting that no longer exists is dropped
/// and named. Refused, naming the setting, when a kept value is not valid here; nothing of a
/// site's own choice is ever replaced by a default silently.
pub(crate) fn carried(body: &[u8]) -> Result<Carried, ConfigurationError> {
    use serde_json::Value;
    // A key named twice is damage, not an earlier layout: one of the two values would win unseen.
    if !unique_keys(body) {
        return Err(ConfigurationError::Invalid);
    }
    let Ok(Value::Object(old)) = serde_json::from_slice::<Value>(body) else {
        return Err(ConfigurationError::Invalid);
    };
    let defaults =
        serde_json::to_value(bootstrap_policy()?).map_err(|_| ConfigurationError::Invalid)?;
    let mut kept = Vec::new();
    let mut added = Vec::new();
    let mut dropped = Vec::new();
    leaves(
        &Value::Object(old),
        &defaults,
        "",
        &mut kept,
        &mut added,
        &mut dropped,
    );
    let fits = |candidate: &Value| {
        serde_json::from_value::<ConfigurationPolicy>(candidate.clone())
            .ok()
            .is_some_and(|policy| policy.validate().is_ok())
    };
    let mut merged = defaults.clone();
    for (path, value) in &kept {
        set(&mut merged, path, value.clone());
    }
    if !fits(&merged) {
        // Name the stored value this version cannot take: the first that fails on its own.
        for (path, value) in &kept {
            let mut alone = defaults.clone();
            set(&mut alone, path, value.clone());
            if !fits(&alone) {
                return Err(ConfigurationError::NotCarried {
                    setting: path.clone(),
                });
            }
        }
        return Err(ConfigurationError::Invalid);
    }
    let policy: ConfigurationPolicy =
        serde_json::from_value(merged).map_err(|_| ConfigurationError::Invalid)?;
    policy.validate()?;
    Ok(Carried {
        policy,
        added,
        dropped,
    })
}
/// Whether no object in `body` names a key twice.
fn unique_keys(body: &[u8]) -> bool {
    use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
    struct Unique;
    impl<'de> DeserializeSeed<'de> for Unique {
        type Value = ();
        fn deserialize<D: Deserializer<'de>>(self, from: D) -> Result<(), D::Error> {
            from.deserialize_any(Unique)
        }
    }
    impl<'de> Visitor<'de> for Unique {
        type Value = ();
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a JSON value")
        }
        fn visit_bool<E>(self, _: bool) -> Result<(), E> {
            Ok(())
        }
        fn visit_i64<E>(self, _: i64) -> Result<(), E> {
            Ok(())
        }
        fn visit_u64<E>(self, _: u64) -> Result<(), E> {
            Ok(())
        }
        fn visit_f64<E>(self, _: f64) -> Result<(), E> {
            Ok(())
        }
        fn visit_str<E>(self, _: &str) -> Result<(), E> {
            Ok(())
        }
        fn visit_unit<E>(self) -> Result<(), E> {
            Ok(())
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
            while items.next_element_seed(Unique)?.is_some() {}
            Ok(())
        }
        fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<(), A::Error> {
            let mut seen = std::collections::BTreeSet::new();
            while let Some(key) = fields.next_key::<String>()? {
                if !seen.insert(key) {
                    return Err(A::Error::custom("a key is named twice"));
                }
                fields.next_value_seed(Unique)?;
            }
            Ok(())
        }
    }
    let mut from = serde_json::Deserializer::from_slice(body);
    Unique.deserialize(&mut from).is_ok() && from.end().is_ok()
}
/// Walks stored and default settings together: stored leaves the defaults also name are kept,
/// default leaves the stored revision lacks are added, stored leaves without a default are dropped.
fn leaves(
    old: &serde_json::Value,
    defaults: &serde_json::Value,
    path: &str,
    kept: &mut Vec<(String, serde_json::Value)>,
    added: &mut Vec<String>,
    dropped: &mut Vec<String>,
) {
    use serde_json::Value;
    let (Value::Object(old), Value::Object(defaults)) = (old, defaults) else {
        kept.push((path.to_owned(), old.clone()));
        return;
    };
    let join = |path: &str, key: &str| {
        if path.is_empty() {
            key.to_owned()
        } else {
            format!("{path}.{key}")
        }
    };
    for (key, value) in old {
        let child = join(path, key);
        match defaults.get(key) {
            Some(default) => leaves(value, default, &child, kept, added, dropped),
            None => dropped.push(child),
        }
    }
    for key in defaults.keys().filter(|key| !old.contains_key(*key)) {
        added.push(join(path, key));
    }
}
fn set(root: &mut serde_json::Value, path: &str, value: serde_json::Value) {
    let mut at = root;
    let mut parts = path.split('.').peekable();
    while let Some(part) = parts.next() {
        let Some(next) = at.get_mut(part) else { return };
        if parts.peek().is_none() {
            *next = value;
            return;
        }
        at = next;
    }
}

/// Apply a numeric candidate using the same typed policy validation as full documents.
pub fn with_numeric_value(
    policy: ConfigurationPolicy,
    name: &str,
    value: u64,
) -> Result<ConfigurationPolicy, ConfigurationError> {
    let (group, field) = name.split_once('.').ok_or(ConfigurationError::Invalid)?;
    let mut body = serde_json::to_value(policy).map_err(|_| ConfigurationError::Invalid)?;
    let slot = body
        .get_mut(group)
        .and_then(|g| g.get_mut(field))
        .ok_or(ConfigurationError::Invalid)?;
    *slot = serde_json::Value::from(value);
    let candidate: ConfigurationPolicy =
        serde_json::from_value(body).map_err(|_| ConfigurationError::Invalid)?;
    candidate.validate()?;
    Ok(candidate)
}

fn configure(db: &Connection) -> Result<(), ConfigurationError> {
    db.busy_timeout(Duration::ZERO).map_err(error)?;
    db.set_limit(
        rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
        (MAX_SNAPSHOT_BYTES * 2) as i32,
    )
    .map_err(error)?;
    db.pragma_update(None, "trusted_schema", false)
        .map_err(error)?;
    Ok(())
}
fn schema(db: &Connection) -> Result<(), ConfigurationError> {
    let count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
            [],
            |r| r.get(0),
        )
        .map_err(error)?;
    if count != 2 {
        return Err(ConfigurationError::Invalid);
    }
    let mut stmt = db
        .prepare("SELECT type,name FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY name")
        .map_err(error)?;
    let objects = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    if objects
        != vec![
            ("table".to_owned(), "desired".to_owned()),
            ("table".to_owned(), "revisions".to_owned()),
        ]
    {
        return Err(ConfigurationError::Invalid);
    }
    Ok(())
}
/// Shipped seed used only when explicitly creating a new store or for legacy
/// library constructors without a repository. Never use after a store error.
pub fn bootstrap_policy() -> Result<ConfigurationPolicy, ConfigurationError> {
    let mut raw: toml::Table = toml::from_str(DEFAULTS).map_err(|_| ConfigurationError::Invalid)?;
    let planning: toml::Table = toml::from_str(include_str!(
        "../../../config/recovery-planner-defaults.toml"
    ))
    .map_err(|_| ConfigurationError::Invalid)?;
    for (key, value) in planning {
        if raw.insert(key, value).is_some() {
            return Err(ConfigurationError::Invalid);
        }
    }
    let host: toml::Table = toml::from_str(include_str!("../../../config/host-defaults.toml"))
        .map_err(|_| ConfigurationError::Invalid)?;
    for (key, value) in host {
        if raw.insert(key, value).is_some() {
            return Err(ConfigurationError::Invalid);
        }
    }
    let policy: ConfigurationPolicy = toml::Value::Table(raw)
        .try_into()
        .map_err(|_| ConfigurationError::Invalid)?;
    policy.validate()?;
    Ok(policy)
}
fn error(value: rusqlite::Error) -> ConfigurationError {
    match value.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => {
            ConfigurationError::Busy
        }
        Some(rusqlite::ErrorCode::DiskFull) => ConfigurationError::Capacity,
        _ => ConfigurationError::Unavailable,
    }
}
fn digest(parent: Option<Hash32>, by: &ActorId, at: TimestampMs, body: &[u8]) -> Hash32 {
    let mut hash = Sha256::new();
    hash.update(b"kyubi/config-revision/v1\0");
    hash.update([u8::from(parent.is_some())]);
    if let Some(parent) = parent {
        hash.update(parent.as_bytes());
    }
    hash.update((by.as_str().len() as u64).to_le_bytes());
    hash.update(by.as_str().as_bytes());
    hash.update(at.get().to_le_bytes());
    hash.update(body);
    Hash32::from_bytes(hash.finalize().into())
}
/// Hash only runtime-affecting values for the collector's active snapshot.
/// Terminal-only edits do not masquerade as collector reconfiguration.
pub fn runtime_digest(policy: &ConfigurationPolicy) -> Result<Hash32, ConfigurationError> {
    let bytes = serde_json::to_vec(&(
        policy.runtime,
        policy.recovery,
        policy.planning,
        policy.collector,
        policy.supervision,
        policy.fault_controls,
        policy.storage,
        policy.ingress,
        policy.publishing,
        policy.admission,
    ))
    .map_err(|_| ConfigurationError::Invalid)?;
    Ok(Hash32::from_bytes(Sha256::digest(bytes).into()))
}
/// Concrete local repository. SQLite writes must run off UI/hot-path threads.
pub struct Database {
    db: Connection,
}
impl Database {
    /// Create a new store once; existing invalid stores never re-bootstrap.
    /// The path must resolve inside host-selected local state storage.
    pub fn open(
        path: &Path,
        seed: ConfigurationPolicy,
        at: TimestampMs,
    ) -> Result<Self, ConfigurationError> {
        seed.validate()?;
        let parent = path.parent().ok_or(ConfigurationError::Invalid)?;
        kyubi_fs::create_dir_durable(parent).map_err(|_| ConfigurationError::Unavailable)?;
        let (file, created) = match std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)
        {
            Ok(file) => (file, true),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let metadata =
                    std::fs::symlink_metadata(path).map_err(|_| ConfigurationError::Unavailable)?;
                if !metadata.is_file() || metadata.len() == 0 {
                    return Err(ConfigurationError::Invalid);
                }
                (
                    std::fs::OpenOptions::new()
                        .write(true)
                        .open(path)
                        .map_err(|_| ConfigurationError::Unavailable)?,
                    false,
                )
            }
            Err(_) => return Err(ConfigurationError::Unavailable),
        };
        kyubi_fs::owner_only(path).map_err(|_| ConfigurationError::Unavailable)?;
        file.sync_all()
            .map_err(|_| ConfigurationError::Unavailable)?;
        let mut db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(error)?;
        configure(&db)?;
        db.pragma_update(None, "synchronous", "FULL")
            .map_err(error)?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error)?;
        let objects: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
                [],
                |r| r.get(0),
            )
            .map_err(error)?;
        if objects == 0 && !created {
            return Err(ConfigurationError::Invalid);
        }
        if objects == 0 {
            tx.execute_batch("CREATE TABLE revisions(digest TEXT PRIMARY KEY,parent TEXT,actor TEXT NOT NULL,at_ms INTEGER NOT NULL,body BLOB NOT NULL);
                CREATE TABLE desired(singleton INTEGER PRIMARY KEY CHECK(singleton=1),schema_version INTEGER NOT NULL,digest TEXT NOT NULL);").map_err(error)?;
            let by = ActorId::new("bootstrap").map_err(|_| ConfigurationError::Invalid)?;
            let body = serde_json::to_vec(&seed).map_err(|_| ConfigurationError::Invalid)?;
            let revision = digest(None, &by, at, &body);
            tx.execute(
                "INSERT INTO revisions VALUES (?,?,?,?,?)",
                params![
                    revision.to_string(),
                    Option::<String>::None,
                    by.as_str(),
                    at.get(),
                    body
                ],
            )
            .map_err(error)?;
            tx.execute(
                "INSERT INTO desired VALUES (1,?,?)",
                params![SCHEMA_VERSION, revision.to_string()],
            )
            .map_err(error)?;
        }
        schema(&tx)?;
        Self::carry(&tx, at)?;
        tx.commit().map_err(error)?;
        kyubi_fs::sync_dir(parent).map_err(|_| ConfigurationError::Unavailable)?;
        let value = Self { db };
        value.snapshot()?;
        Ok(value)
    }
    /// Read an existing store without creating it or changing its journal/permissions.
    pub fn read(path: &Path) -> Result<Self, ConfigurationError> {
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(error)?;
        configure(&db)?;
        schema(&db)?;
        let value = Self { db };
        value.snapshot()?;
        Ok(value)
    }
    /// An upgrade keeps a site's settings: when the desired revision was written in an earlier
    /// layout and carries into this one, the carried policy is stored as a new revision whose
    /// parent is the old one (which stays, so the step can be read and undone). A revision that
    /// does not carry is left untouched; reading it then says which setting stopped it.
    fn carry(db: &Connection, at: TimestampMs) -> Result<(), ConfigurationError> {
        let current: String = db
            .query_row("SELECT digest FROM desired WHERE singleton=1", [], |r| {
                r.get(0)
            })
            .map_err(error)?;
        let body: Vec<u8> = db
            .query_row(
                "SELECT body FROM revisions WHERE digest=?",
                params![current],
                |r| r.get(0),
            )
            .map_err(error)?;
        if serde_json::from_slice::<ConfigurationPolicy>(&body).is_ok() {
            return Ok(());
        }
        // Only a revision whose own hash still holds is carried: a damaged store is never
        // repaired with defaults (reading it says it is invalid).
        let Ok(old) = Self::load(db, &current) else {
            return Ok(());
        };
        let parent = old.revision;
        let by = ActorId::new("upgrade").map_err(|_| ConfigurationError::Invalid)?;
        let body = serde_json::to_vec(&old.policy).map_err(|_| ConfigurationError::Invalid)?;
        let revision = digest(Some(parent), &by, at, &body);
        db.execute(
            "INSERT INTO revisions VALUES (?,?,?,?,?)",
            params![revision.to_string(), current, by.as_str(), at.get(), body],
        )
        .map_err(error)?;
        db.execute(
            "UPDATE desired SET digest=? WHERE singleton=1",
            params![revision.to_string()],
        )
        .map_err(error)?;
        Ok(())
    }
    fn load(db: &Connection, revision: &str) -> Result<ConfigurationSnapshot, ConfigurationError> {
        let size: i64 = db
            .query_row(
                "SELECT length(body) FROM revisions WHERE digest=?",
                params![revision],
                |r| r.get(0),
            )
            .map_err(error)?;
        if size < 0 || size as u64 > MAX_SNAPSHOT_BYTES as u64 {
            return Err(ConfigurationError::Invalid);
        }
        let (parent, by, at, body): (Option<String>, String, i64, Vec<u8>) = db
            .query_row(
                "SELECT parent,actor,at_ms,body FROM revisions WHERE digest=?",
                params![revision],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(error)?;
        let parent = parent
            .map(|value| value.parse().map_err(|_| ConfigurationError::Invalid))
            .transpose()?;
        let by = ActorId::new(by).map_err(|_| ConfigurationError::Invalid)?;
        let at = TimestampMs::new(at);
        let expected: Hash32 = revision.parse().map_err(|_| ConfigurationError::Invalid)?;
        if digest(parent, &by, at, &body) != expected {
            return Err(ConfigurationError::Invalid);
        }
        let policy = decode_policy(&body)?;
        Ok(ConfigurationSnapshot {
            revision: expected,
            parent,
            by,
            at,
            policy,
        })
    }
    /// Bounded revision history following explicit parent references, newest first.
    pub fn history(
        &self,
        start: Hash32,
        limit: std::num::NonZeroUsize,
    ) -> Result<Vec<ConfigurationSnapshot>, ConfigurationError> {
        const MAX_HISTORY_PAGE: usize = 1000;
        if limit.get() > MAX_HISTORY_PAGE {
            return Err(ConfigurationError::Capacity);
        }
        let mut next = Some(start);
        let mut seen = std::collections::HashSet::new();
        let mut result = Vec::new();
        while let Some(revision) = next {
            if !seen.insert(revision) {
                return Err(ConfigurationError::Invalid);
            }
            let snapshot = Self::load(&self.db, &revision.to_string())?;
            next = snapshot.parent;
            result.push(snapshot);
            if result.len() == limit.get() {
                break;
            }
        }
        Ok(result)
    }
}
impl ConfigurationRepository for Database {
    fn snapshot(&self) -> Result<ConfigurationSnapshot, ConfigurationError> {
        let (count,version,revision):(i64,i64,String)=self.db.query_row("SELECT (SELECT COUNT(*) FROM desired),schema_version,digest FROM desired WHERE singleton=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(error)?;
        if count != 1 || version != SCHEMA_VERSION {
            return Err(ConfigurationError::Invalid);
        }
        let snapshot = Self::load(&self.db, &revision)?;
        let pages: i64 = self
            .db
            .pragma_query_value(None, "page_count", |r| r.get(0))
            .map_err(error)?;
        let page_size: i64 = self
            .db
            .pragma_query_value(None, "page_size", |r| r.get(0))
            .map_err(error)?;
        if pages.saturating_mul(page_size) as u64
            > snapshot.policy.repository.max_database_bytes.get() as u64
        {
            return Err(ConfigurationError::Capacity);
        }
        Ok(snapshot)
    }
    fn update(
        &mut self,
        expected: Hash32,
        policy: ConfigurationPolicy,
        by: ActorId,
        at: TimestampMs,
    ) -> Result<ConfigurationSnapshot, ConfigurationError> {
        policy.validate()?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error)?;
        let current: String = tx
            .query_row("SELECT digest FROM desired WHERE singleton=1", [], |r| {
                r.get(0)
            })
            .map_err(error)?;
        if current != expected.to_string() {
            return Err(ConfigurationError::Stale);
        }
        let old = Self::load(&tx, &current)?;
        if old.policy == policy {
            return Ok(old);
        }
        let page_size: i64 = tx
            .pragma_query_value(None, "page_size", |r| r.get(0))
            .map_err(error)?;
        let pages = i64::try_from(policy.repository.max_database_bytes.get())
            .map_err(|_| ConfigurationError::Invalid)?
            / page_size;
        let current_pages: i64 = tx
            .pragma_query_value(None, "page_count", |r| r.get(0))
            .map_err(error)?;
        if pages < current_pages {
            return Err(ConfigurationError::Capacity);
        }
        tx.pragma_update(None, "max_page_count", pages)
            .map_err(error)?;
        let body = serde_json::to_vec(&policy).map_err(|_| ConfigurationError::Invalid)?;
        if body.len() > MAX_SNAPSHOT_BYTES {
            return Err(ConfigurationError::Capacity);
        }
        let revision = digest(Some(expected), &by, at, &body);
        tx.execute(
            "INSERT INTO revisions VALUES (?,?,?,?,?)",
            params![
                revision.to_string(),
                expected.to_string(),
                by.as_str(),
                at.get(),
                body
            ],
        )
        .map_err(error)?;
        tx.execute(
            "UPDATE desired SET digest=? WHERE singleton=1",
            params![revision.to_string()],
        )
        .map_err(error)?;
        tx.commit().map_err(error)?;
        self.snapshot()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod obsolete_tests {
    use super::*;
    /// Where a named setting sits, found in the shipped policy and never typed here.
    fn section_of(current: &serde_json::Value, setting: &str) -> String {
        current
            .as_object()
            .unwrap()
            .iter()
            .find(|(_, fields)| fields.get(setting).is_some())
            .map(|(section, _)| section.clone())
            .unwrap()
    }
    /// An upgrade keeps a site's settings: a revision an earlier layout wrote is carried into
    /// this one, value by value, and a value that cannot be is named.
    #[test]
    fn earlier_revisions_are_carried_into_this_layout_and_a_value_that_cannot_be_is_named() {
        let shipped = bootstrap_policy().unwrap();
        let current = serde_json::to_value(shipped).unwrap();
        // A whole section the older layout did not have yet: the shipped defaults.
        for missing in ["inspection", "packages", "fault_controls"] {
            let mut body = current.clone();
            body.as_object_mut().unwrap().remove(missing);
            let got = carried(&serde_json::to_vec(&body).unwrap()).unwrap();
            assert_eq!(got.policy, shipped);
            assert_eq!(got.added, [missing.to_owned()]);
            assert!(got.dropped.is_empty());
        }
        // One setting added inside a section (what stopped the first real upgrade), while the
        // site's own value elsewhere is kept, and a setting that no longer exists is dropped.
        let queue = section_of(&current, "live_queue");
        let was = current[&queue]["live_queue"].as_u64().unwrap();
        let (grown, new_setting) = current
            .as_object()
            .unwrap()
            .iter()
            .find_map(|(section, fields)| {
                let name = fields.as_object()?.keys().find(|k| *k != "live_queue")?;
                (section != &queue).then(|| (section.clone(), name.clone()))
            })
            .unwrap();
        let mut body = current.clone();
        body[&queue]["live_queue"] = serde_json::json!(was * 2);
        body[&grown].as_object_mut().unwrap().remove(&new_setting);
        body[&grown]["gone_setting"] = serde_json::json!(1);
        let got = carried(&serde_json::to_vec(&body).unwrap()).unwrap();
        let after = serde_json::to_value(got.policy).unwrap();
        assert_eq!(after[&queue]["live_queue"], serde_json::json!(was * 2));
        assert_eq!(after[&grown][&new_setting], current[&grown][&new_setting]);
        assert_eq!(got.added, [format!("{grown}.{new_setting}")]);
        assert_eq!(got.dropped, [format!("{grown}.gone_setting")]);
        // A stored value this version cannot take is named; nothing is replaced silently.
        let mut bad = body.clone();
        bad[&queue]["live_queue"] = serde_json::json!("many");
        assert_eq!(
            carried(&serde_json::to_vec(&bad).unwrap()),
            Err(ConfigurationError::NotCarried {
                setting: format!("{queue}.live_queue")
            })
        );
        // Every layout this project ever wrote either carries or names what stops it.
        for old in [
            &include_bytes!("../tests/fixtures/policy-v1.json")[..],
            &include_bytes!("../tests/fixtures/policy-v2.json")[..],
            &include_bytes!("../tests/fixtures/policy-v3.json")[..],
            &include_bytes!("../tests/fixtures/policy-v4.json")[..],
        ] {
            match carried(old) {
                Ok(got) => got.policy.validate().unwrap(),
                Err(ConfigurationError::NotCarried { setting }) => assert!(!setting.is_empty()),
                Err(other) => panic!("an old layout gave no cause: {other:?}"),
            }
        }
        // The store: read-only readers are served the carried policy; the next open that may
        // write stores it as a new revision on top of the old one, which stays.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.db");
        let old_body = serde_json::to_vec(&body).unwrap();
        let hash = {
            let db = Database::open(&path, shipped, TimestampMs::new(1)).unwrap();
            let first = db.snapshot().unwrap();
            let hash = digest(None, &first.by, first.at, &old_body);
            db.db
                .execute(
                    "UPDATE revisions SET digest=?,body=?",
                    params![hash.to_string(), old_body],
                )
                .unwrap();
            db.db
                .execute("UPDATE desired SET digest=?", params![hash.to_string()])
                .unwrap();
            hash
        };
        let read = Database::read(&path).unwrap().snapshot().unwrap();
        assert_eq!(read.revision, hash);
        assert_eq!(serde_json::to_value(read.policy).unwrap(), after);
        let opened = Database::open(&path, shipped, TimestampMs::new(2)).unwrap();
        let now = opened.snapshot().unwrap();
        assert_eq!(now.parent, Some(hash));
        assert_eq!(now.by.as_str(), "upgrade");
        assert_eq!(serde_json::to_value(now.policy).unwrap(), after);
        let history = opened
            .history(now.revision, std::num::NonZeroUsize::new(8).unwrap())
            .unwrap();
        assert_eq!(history.len(), 2);
        // Opened again: nothing more to carry, no further revision.
        drop(opened);
        let again = Database::open(&path, shipped, TimestampMs::new(3)).unwrap();
        assert_eq!(again.snapshot().unwrap().revision, now.revision);
    }
    #[test]
    fn current_revisions_still_decode_a_duplicate_is_invalid_and_an_unknown_setting_is_dropped_by_name()
     {
        let policy = bootstrap_policy().unwrap();
        let modern = serde_json::to_string(&policy).unwrap();
        assert_eq!(decode_policy(modern.as_bytes()), Ok(policy));
        let duplicate = modern.replace(
            "\"live_queue\":1024",
            "\"live_queue\":1024,\"live_queue\":17",
        );
        assert_ne!(duplicate, modern);
        assert_eq!(
            decode_policy(duplicate.as_bytes()),
            Err(ConfigurationError::Invalid)
        );
        let mut unknown = serde_json::to_value(policy).unwrap();
        unknown
            .as_object_mut()
            .unwrap()
            .insert("unknown_packages".into(), serde_json::json!({}));
        // A setting this version does not have (a later or an earlier one did): dropped, by name.
        let got = carried(&serde_json::to_vec(&unknown).unwrap()).unwrap();
        assert_eq!(got.policy, policy);
        assert_eq!(got.dropped, ["unknown_packages".to_owned()]);
        assert!(got.added.is_empty());
    }
}

/// Installed delivery host policy ceilings, captured at activation.
pub mod installed_sinks;
