//! SQLite adapter for immutable desired runtime policies. No vendor/UI logic.
use kyubi_core::{ActorId, Hash32, TimestampMs, configuration::*};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};

const SCHEMA_VERSION: i64 = 1;
const MAX_SNAPSHOT_BYTES: usize = 64 * 1024;
const DEFAULTS: &str = include_str!("../../../config/runtime-defaults.toml");
pub mod appearance;
pub mod document;
pub mod input;
pub mod installed_sources;
pub mod packages;
pub mod setup;
pub mod workspace_snapshot;

// Stored policy layouts are decoded strictly before adding frozen historical behavior.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct V1Policy {
    runtime: RuntimePolicy,
    ui: UiPolicy,
    security: SecurityPolicy,
    repository: RepositoryPolicy,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct V2Policy {
    runtime: RuntimePolicy,
    ui: UiPolicy,
    security: SecurityPolicy,
    repository: RepositoryPolicy,
    recovery: RecoveryPolicy,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct V3Policy {
    runtime: RuntimePolicy,
    ui: UiPolicy,
    security: SecurityPolicy,
    repository: RepositoryPolicy,
    recovery: RecoveryPolicy,
    planning: PlanningPolicy,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FrozenHost {
    admission: AdmissionPolicy,
    collector: CollectorPolicy,
    storage: StoragePolicy,
    ingress: IngressPolicy,
    presentation: PresentationPolicy,
    publishing: PublishingPolicy,
    gateway: GatewayPolicy,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct V4Policy {
    runtime: RuntimePolicy,
    ui: UiPolicy,
    security: SecurityPolicy,
    repository: RepositoryPolicy,
    recovery: RecoveryPolicy,
    planning: PlanningPolicy,
    admission: AdmissionPolicy,
    collector: CollectorPolicy,
    storage: StoragePolicy,
    ingress: IngressPolicy,
    presentation: PresentationPolicy,
    publishing: PublishingPolicy,
    gateway: GatewayPolicy,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct V5Policy {
    runtime: RuntimePolicy,
    ui: UiPolicy,
    security: SecurityPolicy,
    repository: RepositoryPolicy,
    recovery: RecoveryPolicy,
    planning: PlanningPolicy,
    admission: AdmissionPolicy,
    collector: CollectorPolicy,
    storage: StoragePolicy,
    ingress: IngressPolicy,
    presentation: PresentationPolicy,
    publishing: PublishingPolicy,
    gateway: GatewayPolicy,
    supervision: SupervisionPolicy,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct V6Policy {
    runtime: RuntimePolicy,
    ui: UiPolicy,
    security: SecurityPolicy,
    repository: RepositoryPolicy,
    recovery: RecoveryPolicy,
    planning: PlanningPolicy,
    admission: AdmissionPolicy,
    collector: CollectorPolicy,
    storage: StoragePolicy,
    ingress: IngressPolicy,
    presentation: PresentationPolicy,
    publishing: PublishingPolicy,
    gateway: GatewayPolicy,
    supervision: SupervisionPolicy,
    inspection: InspectionPolicy,
}
fn bootstrap_fault_controls() -> Result<kyubi_core::fault_control::FaultControls, ConfigurationError>
{
    #[derive(serde::Deserialize)]
    struct Host {
        fault_controls: kyubi_core::fault_control::FaultControls,
    }
    let host: Host = toml::from_str(include_str!("../../../config/host-defaults.toml"))
        .map_err(|_| ConfigurationError::Invalid)?;
    Ok(host.fault_controls)
}
fn legacy_packages(admission: AdmissionPolicy) -> Result<PackagesPolicy, ConfigurationError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Frozen {
        packages: PackagesPolicy,
    }
    let frozen: Frozen = toml::from_str(include_str!("../../../config/runtime-v6-packages.toml"))
        .map_err(|_| ConfigurationError::Invalid)?;
    // Newly introduced budgets fit the already-approved legacy envelope. Existing
    // values are never expanded or rewritten, even on smaller deployments.
    let mut packages = frozen.packages;
    packages.installed_bytes = packages.installed_bytes.min(admission.max_database_bytes);
    packages.package_bytes = packages.package_bytes.min(packages.installed_bytes);
    packages.document_bytes = packages
        .document_bytes
        .min(packages.package_bytes)
        .min(admission.max_capacity);
    packages.copy_chunk_bytes = packages
        .copy_chunk_bytes
        .min(packages.package_bytes)
        .min(admission.max_capacity);
    packages.scan_entries = packages.scan_entries.min(admission.max_capacity);
    packages.files = packages.files.min(packages.scan_entries);
    packages.versions = packages.versions.min(admission.max_capacity);
    Ok(packages)
}
fn extend_v6(old: V6Policy) -> Result<ConfigurationPolicy, ConfigurationError> {
    let policy = ConfigurationPolicy {
        fault_controls: bootstrap_fault_controls()?,
        runtime: old.runtime,
        ui: old.ui,
        security: old.security,
        repository: old.repository,
        recovery: old.recovery,
        planning: old.planning,
        admission: old.admission,
        collector: old.collector,
        storage: old.storage,
        ingress: old.ingress,
        presentation: old.presentation,
        publishing: old.publishing,
        gateway: old.gateway,
        supervision: old.supervision,
        inspection: old.inspection,
        packages: legacy_packages(old.admission)?,
    };
    policy.validate()?;
    Ok(policy)
}
fn legacy_inspection() -> Result<InspectionPolicy, ConfigurationError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Frozen {
        inspection: InspectionPolicy,
    }
    let frozen: Frozen = toml::from_str(include_str!("../../../config/runtime-v5-inspection.toml"))
        .map_err(|_| ConfigurationError::Invalid)?;
    Ok(frozen.inspection)
}
fn extend_v5(old: V5Policy) -> Result<ConfigurationPolicy, ConfigurationError> {
    let policy = ConfigurationPolicy {
        fault_controls: bootstrap_fault_controls()?,
        runtime: old.runtime,
        ui: old.ui,
        security: old.security,
        repository: old.repository,
        recovery: old.recovery,
        planning: old.planning,
        collector: old.collector,
        admission: old.admission,
        storage: old.storage,
        ingress: old.ingress,
        presentation: old.presentation,
        publishing: old.publishing,
        gateway: old.gateway,
        supervision: old.supervision,
        inspection: legacy_inspection()?,
        packages: legacy_packages(old.admission)?,
    };
    policy.validate()?;
    Ok(policy)
}
fn legacy_supervision() -> Result<SupervisionPolicy, ConfigurationError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Frozen {
        supervision: SupervisionPolicy,
    }
    let frozen: Frozen =
        toml::from_str(include_str!("../../../config/runtime-v4-supervision.toml"))
            .map_err(|_| ConfigurationError::Invalid)?;
    Ok(frozen.supervision)
}
fn extend_v4(old: V4Policy) -> Result<ConfigurationPolicy, ConfigurationError> {
    let policy = ConfigurationPolicy {
        fault_controls: bootstrap_fault_controls()?,
        runtime: old.runtime,
        ui: old.ui,
        security: old.security,
        repository: old.repository,
        recovery: old.recovery,
        planning: old.planning,
        admission: old.admission,
        collector: old.collector,
        storage: old.storage,
        ingress: old.ingress,
        presentation: old.presentation,
        publishing: old.publishing,
        gateway: old.gateway,
        supervision: legacy_supervision()?,
        inspection: legacy_inspection()?,
        packages: legacy_packages(old.admission)?,
    };
    policy.validate()?;
    Ok(policy)
}
fn extend_host(old: V3Policy) -> Result<ConfigurationPolicy, ConfigurationError> {
    let frozen: FrozenHost = toml::from_str(include_str!("../../../config/runtime-v3-host.toml"))
        .map_err(|_| ConfigurationError::Invalid)?;
    let policy = ConfigurationPolicy {
        fault_controls: bootstrap_fault_controls()?,
        runtime: old.runtime,
        ui: old.ui,
        security: old.security,
        repository: old.repository,
        recovery: old.recovery,
        planning: old.planning,
        collector: frozen.collector,
        admission: frozen.admission,
        storage: frozen.storage,
        ingress: frozen.ingress,
        presentation: frozen.presentation,
        publishing: frozen.publishing,
        gateway: frozen.gateway,
        supervision: legacy_supervision()?,
        inspection: legacy_inspection()?,
        packages: legacy_packages(frozen.admission)?,
    };
    policy.validate()?;
    Ok(policy)
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyRecovery {
    recovery: RecoveryPolicy,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyPlanning {
    planning: PlanningPolicy,
}

pub(crate) fn decode_legacy_policy(
    body: &[u8],
    version: u32,
) -> Result<ConfigurationPolicy, ConfigurationError> {
    if version == 6 {
        return extend_v6(serde_json::from_slice(body).map_err(|_| ConfigurationError::Invalid)?);
    }
    if version == 5 {
        return extend_v5(serde_json::from_slice(body).map_err(|_| ConfigurationError::Invalid)?);
    }
    if version == 4 {
        return extend_v4(serde_json::from_slice(body).map_err(|_| ConfigurationError::Invalid)?);
    }
    if version == 3 {
        return extend_host(serde_json::from_slice(body).map_err(|_| ConfigurationError::Invalid)?);
    }
    let old = match version {
        1 => {
            let old: V1Policy =
                serde_json::from_slice(body).map_err(|_| ConfigurationError::Invalid)?;
            let frozen: LegacyRecovery =
                toml::from_str(include_str!("../../../config/runtime-v1-recovery.toml"))
                    .map_err(|_| ConfigurationError::Invalid)?;
            V2Policy {
                runtime: old.runtime,
                ui: old.ui,
                security: old.security,
                repository: old.repository,
                recovery: frozen.recovery,
            }
        }
        2 => serde_json::from_slice(body).map_err(|_| ConfigurationError::Invalid)?,
        _ => return Err(ConfigurationError::Invalid),
    };
    let frozen: LegacyPlanning =
        toml::from_str(include_str!("../../../config/runtime-v2-planning.toml"))
            .map_err(|_| ConfigurationError::Invalid)?;
    extend_host(V3Policy {
        runtime: old.runtime,
        ui: old.ui,
        security: old.security,
        repository: old.repository,
        recovery: old.recovery,
        planning: frozen.planning,
    })
}
pub(crate) fn decode_policy(body: &[u8]) -> Result<ConfigurationPolicy, ConfigurationError> {
    if let Ok(policy) = serde_json::from_slice::<ConfigurationPolicy>(body) {
        policy.validate()?;
        return Ok(policy);
    }
    decode_legacy_policy(body, 6)
        .or_else(|_| decode_legacy_policy(body, 5))
        .or_else(|_| decode_legacy_policy(body, 4))
        .or_else(|_| decode_legacy_policy(body, 3))
        .or_else(|_| decode_legacy_policy(body, 2))
        .or_else(|_| decode_legacy_policy(body, 1))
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
mod compatibility_tests {
    #[test]
    fn v6_policy_retains_bytes_and_uses_frozen_package_limits() {
        let policy = super::bootstrap_policy().unwrap();
        let mut old = serde_json::to_value(policy).unwrap();
        old.as_object_mut().unwrap().remove("packages");
        old.as_object_mut().unwrap().remove("fault_controls");
        let bytes = serde_json::to_vec(&old).unwrap();
        let decoded = super::decode_legacy_policy(&bytes, 6).unwrap();
        assert_eq!(
            decoded.packages,
            super::legacy_packages(policy.admission).unwrap()
        );
        let mut retained = serde_json::to_value(decoded).unwrap();
        retained.as_object_mut().unwrap().remove("packages");
        retained.as_object_mut().unwrap().remove("fault_controls");
        assert_eq!(retained, old);
        let mut invalid = old;
        invalid
            .as_object_mut()
            .unwrap()
            .insert("unknown_packages".into(), serde_json::json!({}));
        assert!(super::decode_legacy_policy(&serde_json::to_vec(&invalid).unwrap(), 6).is_err());
    }
    #[test]
    fn v6_small_deployment_keeps_its_original_admission_envelope() {
        let policy = super::bootstrap_policy().unwrap();
        let mut old = serde_json::to_value(policy).unwrap();
        old.as_object_mut().unwrap().remove("packages");
        old.as_object_mut().unwrap().remove("fault_controls");
        old["admission"]["max_database_bytes"] = serde_json::json!(134217728);
        let decoded = super::decode_legacy_policy(&serde_json::to_vec(&old).unwrap(), 6).unwrap();
        assert_eq!(decoded.admission.max_database_bytes.get(), 134217728);
        assert_eq!(decoded.packages.installed_bytes.get(), 134217728);
        assert_eq!(decoded.packages.package_bytes.get(), 134217728);
        decoded.validate().unwrap();
        let mut retained = serde_json::to_value(decoded).unwrap();
        retained.as_object_mut().unwrap().remove("packages");
        retained.as_object_mut().unwrap().remove("fault_controls");
        assert_eq!(retained, old);
    }
    use super::*;
    #[test]
    fn v4_revision_bytes_custom_values_and_hash_survive_supervision_extension() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.db");
        let db = Database::open(&path, bootstrap_policy().unwrap(), TimestampMs::new(1)).unwrap();
        let first = db.snapshot().unwrap();
        let original = include_bytes!("../tests/fixtures/policy-v4.json").to_vec();
        let old_hash = digest(None, &first.by, first.at, &original);
        db.db
            .execute(
                "UPDATE revisions SET digest=?,body=?",
                params![old_hash.to_string(), original],
            )
            .unwrap();
        db.db
            .execute("UPDATE desired SET digest=?", params![old_hash.to_string()])
            .unwrap();
        drop(db);
        let mut seed = bootstrap_policy().unwrap();
        seed.supervision.control_queue = std::num::NonZeroUsize::new(9).unwrap();
        seed.supervision.readiness_poll_ms = std::num::NonZeroU64::new(73).unwrap();
        let mut db = Database::open(&path, seed, TimestampMs::new(2)).unwrap();
        let old = db.snapshot().unwrap();
        assert_eq!(old.revision, old_hash);
        assert_eq!(old.policy.runtime.live_queue.get(), 19);
        assert_eq!(old.policy.supervision.control_queue.get(), 4);
        assert_eq!(old.policy.supervision.readiness_poll_ms.get(), 20);
        assert_eq!(old.policy.supervision.reap_interval_ms.get(), 100);
        let mut next = old.policy;
        next.supervision.control_queue = std::num::NonZeroUsize::new(2).unwrap();
        assert_ne!(
            runtime_digest(&old.policy).unwrap(),
            runtime_digest(&next).unwrap()
        );
        let saved = db
            .update(
                old_hash,
                next,
                ActorId::new("supervision-test").unwrap(),
                TimestampMs::new(3),
            )
            .unwrap();
        assert_eq!(saved.parent, Some(old_hash));
        let retained: Vec<u8> = db
            .db
            .query_row(
                "SELECT body FROM revisions WHERE digest=?",
                params![old_hash.to_string()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(retained, original);
        assert_eq!(
            db.history(saved.revision, std::num::NonZeroUsize::new(2).unwrap())
                .unwrap(),
            vec![saved, old]
        );
    }
    #[test]
    fn v3_revision_keeps_exact_values_and_uses_frozen_host_defaults() {
        let original = include_bytes!("../tests/fixtures/policy-v3.json");
        let old = decode_policy(original).unwrap();
        assert_eq!(old.planning.skew_margin_ms, 0);
        assert_eq!(old.planning.max_age_ms.get(), 86400000);
        assert_eq!(old.recovery.job_capacity.get(), 4);
        assert_eq!(old.collector.slow_append_ms.get(), 1000);
        let mut body = serde_json::to_value(old).unwrap();
        for key in [
            "admission",
            "collector",
            "storage",
            "ingress",
            "presentation",
            "publishing",
            "gateway",
            "supervision",
            "inspection",
            "packages",
            "fault_controls",
        ] {
            body.as_object_mut().unwrap().remove(key);
        }
        assert_eq!(
            body,
            serde_json::from_slice::<serde_json::Value>(original).unwrap()
        );
        let duplicate = String::from_utf8(original.to_vec()).unwrap().replace(
            "\"skew_margin_ms\":0",
            "\"skew_margin_ms\":0,\"skew_margin_ms\":1",
        );
        assert_ne!(duplicate.as_bytes(), original);
        assert!(decode_policy(duplicate.as_bytes()).is_err());
    }
    #[test]
    fn duplicate_settings_are_rejected_in_modern_and_legacy_revisions() {
        let policy = bootstrap_policy().unwrap();
        let modern = serde_json::to_string(&policy).unwrap();
        let old = include_str!("../tests/fixtures/policy-v1.json").to_owned();
        for body in [modern, old] {
            let duplicate = body.replace(
                "\"live_queue\":1024",
                "\"live_queue\":1024,\"live_queue\":17",
            );
            assert_ne!(duplicate, body);
            assert_eq!(
                decode_policy(duplicate.as_bytes()),
                Err(ConfigurationError::Invalid)
            );
        }
    }
    #[test]
    fn v2_recovery_customisations_and_original_bytes_survive_planning_extension() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.db");
        let db = Database::open(&path, bootstrap_policy().unwrap(), TimestampMs::new(1)).unwrap();
        let first = db.snapshot().unwrap();
        let original = include_bytes!("../tests/fixtures/policy-v2.json").to_vec();
        let old_hash = digest(None, &first.by, first.at, &original);
        db.db
            .execute(
                "UPDATE revisions SET digest=?,body=?",
                params![old_hash.to_string(), original],
            )
            .unwrap();
        db.db
            .execute("UPDATE desired SET digest=?", params![old_hash.to_string()])
            .unwrap();
        drop(db);
        let mut seed = bootstrap_policy().unwrap();
        seed.planning.skew_margin_ms = 0;
        let db = Database::open(&path, seed, TimestampMs::new(2)).unwrap();
        let snapshot = db.snapshot().unwrap();
        assert_eq!(snapshot.revision, old_hash);
        assert_eq!(snapshot.policy.planning.max_age_ms.get(), 604800000);
        assert_eq!(snapshot.policy.planning.skew_margin_ms, 5000);
        assert_eq!(snapshot.policy.planning.chunk_span_ms.get(), 3600000);
        assert_eq!(snapshot.policy.planning.max_chunks.get(), 10000);
        let mut interpreted = serde_json::to_value(snapshot.policy).unwrap();
        for key in [
            "admission",
            "collector",
            "storage",
            "ingress",
            "presentation",
            "publishing",
            "gateway",
            "supervision",
            "inspection",
            "packages",
            "fault_controls",
        ] {
            interpreted.as_object_mut().unwrap().remove(key);
        }
        interpreted.as_object_mut().unwrap().remove("planning");
        assert_eq!(
            interpreted,
            serde_json::from_slice::<serde_json::Value>(&original).unwrap()
        );
        let retained: Vec<u8> = db
            .db
            .query_row(
                "SELECT body FROM revisions WHERE digest=?",
                params![old_hash.to_string()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(retained, original);
    }
    #[test]
    fn old_revision_bytes_and_hash_survive_with_frozen_recovery_semantics() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.db");
        let db = Database::open(&path, bootstrap_policy().unwrap(), TimestampMs::new(1)).unwrap();
        let first = db.snapshot().unwrap();
        let original = include_bytes!("../tests/fixtures/policy-v1.json").to_vec();
        let old_hash = digest(None, &first.by, first.at, &original);
        db.db
            .execute(
                "UPDATE revisions SET digest=?,body=?",
                params![old_hash.to_string(), original],
            )
            .unwrap();
        db.db
            .execute("UPDATE desired SET digest=?", params![old_hash.to_string()])
            .unwrap();
        drop(db);
        let mut different_seed = bootstrap_policy().unwrap();
        different_seed.recovery.rescan_ms = std::num::NonZeroU64::new(77).unwrap();
        let mut reopened = Database::open(&path, different_seed, TimestampMs::new(2)).unwrap();
        let old = reopened.snapshot().unwrap();
        assert_eq!(old.revision, old_hash);
        let expected_recovery = RecoveryPolicy {
            rescan_ms: std::num::NonZeroU64::new(2000).unwrap(),
            settle_ms: std::num::NonZeroU64::new(5000).unwrap(),
            job_capacity: std::num::NonZeroUsize::new(1024).unwrap(),
            recent_per_channel: std::num::NonZeroUsize::new(50000).unwrap(),
            read_slack_ms: std::num::NonZeroU64::new(60000).unwrap(),
            timestamp_probe_records: std::num::NonZeroU32::new(1001).unwrap(),
            live_busy_percent: std::num::NonZeroU32::new(50).unwrap(),
        };
        assert_eq!(old.policy.recovery, expected_recovery);
        let mut interpreted = serde_json::to_value(old.policy).unwrap();
        interpreted.as_object_mut().unwrap().remove("recovery");
        for key in [
            "admission",
            "collector",
            "storage",
            "ingress",
            "presentation",
            "publishing",
            "gateway",
            "supervision",
            "inspection",
            "packages",
            "fault_controls",
        ] {
            interpreted.as_object_mut().unwrap().remove(key);
        }
        interpreted.as_object_mut().unwrap().remove("planning");
        assert_eq!(
            interpreted,
            serde_json::from_slice::<serde_json::Value>(&original).unwrap()
        );
        let retained: Vec<u8> = reopened
            .db
            .query_row(
                "SELECT body FROM revisions WHERE digest=?",
                params![old_hash.to_string()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(retained, original);
        let mut policy = old.policy;
        policy.recovery.job_capacity = std::num::NonZeroUsize::new(3).unwrap();
        let next = reopened
            .update(
                old_hash,
                policy,
                ActorId::new("upgrade-test").unwrap(),
                TimestampMs::new(3),
            )
            .unwrap();
        assert_eq!(next.parent, Some(old_hash));
        assert_eq!(
            reopened
                .history(next.revision, std::num::NonZeroUsize::new(10).unwrap())
                .unwrap(),
            vec![next, old]
        );
    }
    #[test]
    fn v5_revision_bytes_hash_and_custom_values_survive_inspection_extension() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.db");
        let mut policy = bootstrap_policy().unwrap();
        policy.presentation.read_last = std::num::NonZeroUsize::new(7).unwrap();
        let db = Database::open(&path, policy, TimestampMs::new(1)).unwrap();
        let first = db.snapshot().unwrap();
        let mut old = serde_json::to_value(policy).unwrap();
        old.as_object_mut().unwrap().remove("inspection");
        old.as_object_mut().unwrap().remove("packages");
        old.as_object_mut().unwrap().remove("fault_controls");
        let original = serde_json::to_vec(&old).unwrap();
        let old_hash = digest(None, &first.by, first.at, &original);
        db.db
            .execute(
                "UPDATE revisions SET digest=?,body=?",
                params![old_hash.to_string(), original],
            )
            .unwrap();
        db.db
            .execute("UPDATE desired SET digest=?", params![old_hash.to_string()])
            .unwrap();
        drop(db);
        let mut future_seed = policy;
        future_seed.inspection.page_records = std::num::NonZeroUsize::new(1).unwrap();
        let mut db = Database::open(&path, future_seed, TimestampMs::new(2)).unwrap();
        let old = db.snapshot().unwrap();
        assert_eq!(old.revision, old_hash);
        assert_eq!(old.policy.presentation.read_last.get(), 7);
        assert_eq!(old.policy.inspection.page_records.get(), 50);
        let mut next = old.policy;
        next.inspection.page_records = std::num::NonZeroUsize::new(2).unwrap();
        let saved = db
            .update(
                old_hash,
                next,
                ActorId::new("inspection-test").unwrap(),
                TimestampMs::new(3),
            )
            .unwrap();
        assert_eq!(saved.parent, Some(old_hash));
        let retained: Vec<u8> = db
            .db
            .query_row(
                "SELECT body FROM revisions WHERE digest=?",
                params![old_hash.to_string()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(retained, original);
    }
}

/// Installed delivery host policy ceilings, captured at activation.
pub mod installed_sinks;
