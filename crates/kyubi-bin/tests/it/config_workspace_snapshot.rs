//! Disposable version-one bundle/audit evidence; no production workspace is opened.
#![allow(clippy::unwrap_used)]
use kyubi_config::workspace_snapshot::*;
use kyubi_context_contract::context_audit::{ApprovedBy, MappingChange, Provenance};
use kyubi_core::{ActorId, EdgeId, LogId, LogStore as _, Record, TimestampMs};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use std::{path::Path, sync::Arc};

#[test]
fn source_configuration_keeps_legacy_revision_framing_and_separates_v2() {
    use sha2::{Digest, Sha256};
    let mapping = b"mapping";
    let legacy = br#"{"version":1,"devices":[]}"#;
    let mut hash = Sha256::new();
    hash.update(b"\x73elvedge-workspace-revision-v1\0");
    for part in [Some(mapping.as_slice()), None, Some(legacy.as_slice())] {
        hash.update([u8::from(part.is_some())]);
        let bytes = part.unwrap_or_default();
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(bytes);
    }
    let expected = kyubi_core::Hash32::from_bytes(hash.finalize().into()).to_string();
    assert_eq!(revision_digest(mapping, None, legacy), expected);
    let modern = br#"{"version":2,"installed":{"runtimes":[],"connections":[],"submitted":""}}"#;
    assert_ne!(revision_digest(mapping, None, modern), expected);
    assert_ne!(
        revision_digest(mapping, None, modern),
        revision_digest(mapping, Some(b""), modern)
    );
}
fn read_verified(
    store: &Path,
    base: &[u8],
    edge: &EdgeId,
    policy: &kyubi_adapter_contract::configuration::ConfigurationPolicy,
) -> std::io::Result<VerifiedWorkspace> {
    kyubi_config::workspace_snapshot::read_verified(store, base, edge, policy, || {
        kyubi_wal::tail::last_record::<kyubi_context_contract::context_audit::MappingChange>(
            &store.with_file_name("mapping-history"),
            kyubi_core::LogKind::Mapping,
            policy.storage,
            &Default::default(),
            |b| b.plaintext("test fixture"),
        )
        .map(|value| {
            value.map(|(log, change)| MappingAudit {
                log,
                bundle: change.sealed_bundle().map(Into::into),
            })
        })
    })
}
struct NoAlarms;
impl kyubi_core::AlarmSink for NoAlarms {
    fn raise(&self, _: kyubi_core::Alarm) {}
}
async fn reviewed(root: &Path) -> (std::path::PathBuf, Vec<u8>, EdgeId) {
    let base = b"[edge]\nid='snapshot-check'\n".to_vec();
    let store = root.join("mapping.csv");
    let folder = bundles_dir(&store).join("0001");
    std::fs::create_dir_all(&folder).unwrap();
    let mapping = b"reviewed mapping bytes";
    let collection=serde_json::to_vec(&serde_json::json!({"version":1,"config_digest":digest(&base),"devices":[],"component_settings":[]})).unwrap();
    std::fs::write(folder.join("mapping.csv"), mapping).unwrap();
    std::fs::write(folder.join("collection.json"), &collection).unwrap();
    std::fs::write(bundles_dir(&store).join("current"), "0001\n").unwrap();
    let edge = EdgeId::new("snapshot-check").unwrap();
    let config = WalConfig::builder(
        root.join("mapping-history"),
        LogId::mapping(edge.clone()),
        LogMode::Sealing,
        Arc::new(NoAlarms),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut writer = WalWriter::<Sealing>::open(config).await.unwrap();
    writer
        .append(vec![
            Record::of(&MappingChange {
                by: ActorId::new("fixture-reviewer").unwrap(),
                at: TimestampMs::new(1),
                file: "fixture".into(),
                added: 0,
                changed: 0,
                removed: 0,
                approved: ApprovedBy::default(),
                provenance: Some(Provenance {
                    transaction: "fixture-transaction".into(),
                    bundle: "0001".into(),
                    digest: revision_digest(mapping, None, &collection),
                }),
            })
            .unwrap(),
        ])
        .await
        .unwrap();
    writer.close().await.unwrap();
    (store, base, edge)
}
#[tokio::test]
async fn captured_workspace_reopens_and_rejects_modified_stale_cross_collector_pending_and_bad_pointer()
 {
    let root = tempfile::tempdir().unwrap();
    let (store, base, edge) = reviewed(root.path()).await;
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let snapshot = read_verified(&store, &base, &edge, &policy).unwrap();
    assert_eq!(snapshot.bundle, "0001");
    assert!(snapshot.component_settings.is_empty());
    assert_eq!(
        read_verified(&store, &base, &edge, &policy)
            .unwrap()
            .revision,
        snapshot.revision
    );
    assert!(read_verified(&store, b"changed", &edge, &policy).is_err());
    assert!(read_verified(&store, &base, &EdgeId::new("other-edge").unwrap(), &policy).is_err());
    let marker = bundles_dir(&store).join("import.pending");
    std::fs::write(&marker, b"pending fixture").unwrap();
    assert!(read_verified(&store, &base, &edge, &policy).is_err());
    std::fs::remove_file(marker).unwrap();
    let pointer = bundles_dir(&store).join("current");
    for name in ["", "../outside", "..\\outside", "C:outside", ".hidden"] {
        std::fs::write(&pointer, name).unwrap();
        assert!(read_verified(&store, &base, &edge, &policy).is_err());
    }
    std::fs::write(&pointer, "0001\n").unwrap();
    let mapping = bundles_dir(&store).join("0001/mapping.csv");
    let original = std::fs::read(&mapping).unwrap();
    std::fs::write(&mapping, b"changed").unwrap();
    assert!(read_verified(&store, &base, &edge, &policy).is_err());
    std::fs::write(&mapping, original).unwrap();
    let collection = bundles_dir(&store).join("0001/collection.json");
    std::fs::remove_file(collection).unwrap();
    assert!(read_verified(&store, &base, &edge, &policy).is_err());
}
#[test]
fn legacy_mapping_only_and_workspace_hash_domains_keep_their_original_contract() {
    let provenance = Provenance {
        transaction: "legacy".into(),
        bundle: "0001".into(),
        digest: digest(b"mapping"),
    };
    let sealed = SealedBundle::from((provenance.bundle.clone(), provenance.digest.clone()));
    assert!(verify_provenance("0001", &digest(b"mapping"), None, Some(&sealed)).is_ok());
    assert!(verify_provenance("0001", &digest(b"changed"), None, Some(&sealed)).is_err());
    assert_ne!(
        revision_digest(b"ab", Some(b"c"), b"d"),
        revision_digest(b"a", Some(b"bc"), b"d")
    );
    assert_ne!(
        revision_digest(b"a", None, b"d"),
        revision_digest(b"a", Some(b""), b"d")
    );
}

#[tokio::test]
async fn injected_audit_is_read_at_proof_boundary_and_pending_or_changed_capture_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let (store, base, edge) = reviewed(root.path()).await;
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let marker = bundles_dir(&store).join("import.pending");
    std::fs::write(&marker, b"pending").unwrap();
    let result =
        kyubi_config::workspace_snapshot::read_verified(&store, &base, &edge, &policy, || {
            panic!("pending capture must not invoke audit reader")
        });
    assert!(result.is_err());
    std::fs::remove_file(&marker).unwrap();
    let missing =
        kyubi_config::workspace_snapshot::read_verified(&store, &base, &edge, &policy, || Ok(None));
    assert!(
        missing
            .err()
            .unwrap()
            .to_string()
            .contains("no sealed mapping audit")
    );
    let failed =
        kyubi_config::workspace_snapshot::read_verified(&store, &base, &edge, &policy, || {
            Err(std::io::Error::other("reader fixture failed"))
        });
    assert_eq!(failed.err().unwrap().to_string(), "reader fixture failed");
    let result =
        kyubi_config::workspace_snapshot::read_verified(&store, &base, &edge, &policy, || {
            let audit = kyubi_wal::tail::last_record::<
                kyubi_context_contract::context_audit::MappingChange,
            >(
                &store.with_file_name("mapping-history"),
                kyubi_core::LogKind::Mapping,
                policy.storage,
                &Default::default(),
                |b| b.plaintext("test fixture"),
            )?;
            std::fs::write(&marker, b"concurrent import")?;
            Ok(audit.map(|(log, change)| MappingAudit {
                log,
                bundle: change.sealed_bundle().map(Into::into),
            }))
        });
    assert!(
        result
            .err()
            .unwrap()
            .to_string()
            .contains("changed during capture")
    );
}
#[tokio::test]
async fn relocated_reader_rejects_damaged_history_without_mutating_bytes() {
    let root = tempfile::tempdir().unwrap();
    let (store, _, _) = reviewed(root.path()).await;
    let history = store.with_file_name("mapping-history");
    let segment = std::fs::read_dir(&history)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "seg"))
        .unwrap();
    let mut damaged = std::fs::read(&segment).unwrap();
    *damaged.last_mut().unwrap() ^= 1;
    std::fs::write(&segment, &damaged).unwrap();
    assert!(
        kyubi_wal::tail::last_record::<kyubi_context_contract::context_audit::MappingChange>(
            &history,
            kyubi_core::LogKind::Mapping,
            Default::default(),
            &Default::default(),
            |b| b.plaintext("test fixture"),
        )
        .is_err()
    );
    assert_eq!(std::fs::read(&segment).unwrap(), damaged);
    let absent = root.path().join("absent");
    assert!(
        kyubi_wal::tail::last_record::<kyubi_context_contract::context_audit::MappingChange>(
            &absent,
            kyubi_core::LogKind::Mapping,
            Default::default(),
            &Default::default(),
            |b| b.plaintext("test fixture"),
        )
        .unwrap()
        .is_none()
    );
    let manifest = history.join("MANIFEST");
    std::fs::remove_file(&manifest).unwrap();
    std::fs::create_dir(&manifest).unwrap();
    assert!(
        kyubi_wal::tail::last_record::<kyubi_context_contract::context_audit::MappingChange>(
            &history,
            kyubi_core::LogKind::Mapping,
            Default::default(),
            &Default::default(),
            |b| b.plaintext("test fixture"),
        )
        .is_err()
    );
}
