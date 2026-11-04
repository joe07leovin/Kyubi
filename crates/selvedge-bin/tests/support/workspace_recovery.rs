//! Fault boundaries of the existing marker/activation/audit transaction.
use super::tests::{change, edge, history};
use super::*;

#[test]
fn interrupted_combined_revision_recovers_once_before_and_after_activation_and_audit() {
    for phase in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("mapping.csv");
        let mapping = b"mapping-v1";
        let collection = b"collection-v1";
        let name =
            mapping_bundle::stage_revision(&store, mapping, Some(b"rules-v1"), Some(collection))
                .unwrap();
        let mut pending = Pending::of(&name, &digest_of(mapping), &edge(), &change("workspace", 1));
        pending.revision_digest = mapping_bundle::revision_digest(&store, &name).unwrap();
        mapping_bundle::write_marker(&store, &serde_json::to_vec(&pending).unwrap()).unwrap();
        if phase >= 1 {
            mapping_bundle::switch(&store, &name).unwrap();
        }
        if phase >= 2 {
            mapping_history::append(
                &mapping_history::dir_beside(&store),
                &edge(),
                pending.change().unwrap(),
            )
            .unwrap();
        }
        reconcile(&store, &mut Vec::new()).unwrap();
        reconcile(&store, &mut Vec::new()).unwrap();
        assert_eq!(
            mapping_bundle::read_collection(&store).unwrap().as_deref(),
            Some(collection.as_slice())
        );
        assert_eq!(history(&store), vec![pending.change().unwrap()]);
        verify_active(&store).unwrap();
        assert!(mapping_bundle::read_marker(&store).unwrap().is_none());
    }
}

#[test]
fn corrupted_or_missing_workspace_components_never_recover_or_activate() {
    for file in ["mapping.csv", "collection.json", "site-rules.csv"] {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("mapping.csv");
        let name =
            mapping_bundle::stage_revision(&store, b"mapping", Some(b"rules"), Some(b"collection"))
                .unwrap();
        let mut pending = Pending::of(
            &name,
            &digest_of(b"mapping"),
            &edge(),
            &change("workspace", 1),
        );
        pending.revision_digest = mapping_bundle::revision_digest(&store, &name).unwrap();
        mapping_bundle::write_marker(&store, &serde_json::to_vec(&pending).unwrap()).unwrap();
        std::fs::remove_file(mapping_bundle::folder(&store, &name).join(file)).unwrap();
        assert!(reconcile(&store, &mut Vec::new()).is_err(), "{file}");
        assert!(mapping_bundle::current_name(&store).unwrap().is_none());
        assert!(
            mapping_history::last(&mapping_history::dir_beside(&store))
                .unwrap()
                .is_none()
        );
        assert!(mapping_bundle::read_marker(&store).unwrap().is_some());
    }
}

#[test]
fn active_revision_integrity_covers_mapping_rules_and_collection_even_after_marker_removal() {
    for file in ["mapping.csv", "collection.json", "site-rules.csv"] {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("mapping.csv");
        let name =
            mapping_bundle::stage_revision(&store, b"mapping", Some(b"rules"), Some(b"collection"))
                .unwrap();
        let mut pending = Pending::of(
            &name,
            &digest_of(b"mapping"),
            &edge(),
            &change("workspace", 1),
        );
        pending.revision_digest = mapping_bundle::revision_digest(&store, &name).unwrap();
        mapping_bundle::write_marker(&store, &serde_json::to_vec(&pending).unwrap()).unwrap();
        reconcile(&store, &mut Vec::new()).unwrap();
        verify_active(&store).unwrap();
        std::fs::write(mapping_bundle::folder(&store, &name).join(file), b"changed").unwrap();
        assert!(verify_active(&store).is_err(), "{file}");
        if file == "collection.json" {
            std::fs::remove_file(mapping_bundle::folder(&store, &name).join(file)).unwrap();
            assert!(
                verify_active(&store).is_err(),
                "missing collection cannot fall back to legacy"
            );
        }
    }
}

#[test]
fn workspace_digest_known_answer_is_length_framed_and_rule_presence_matters() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("mapping.csv");
    let name =
        mapping_bundle::stage_revision(&store, b"mapping", Some(b"rules"), Some(b"collection"))
            .unwrap();
    assert_eq!(
        mapping_bundle::revision_digest(&store, &name)
            .unwrap()
            .unwrap(),
        "21c41675665748995b42cc60f8f911aeb8d65bc0eddf3ab557918f30b652c42a"
    );
    let without =
        mapping_bundle::stage_revision(&store, b"mapping", None, Some(b"collection")).unwrap();
    let empty =
        mapping_bundle::stage_revision(&store, b"mapping", Some(b""), Some(b"collection")).unwrap();
    assert_ne!(
        mapping_bundle::revision_digest(&store, &without).unwrap(),
        mapping_bundle::revision_digest(&store, &empty).unwrap()
    );
}
