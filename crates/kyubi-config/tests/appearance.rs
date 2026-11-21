//! Appearance file/form equivalence, stale baseline and legacy preservation.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::connection_setup::ConfigurationSettingsOwner;
use kyubi_config::appearance::{self, AppearanceOwner, FileEdit};

fn owner() -> AppearanceOwner {
    AppearanceOwner {
        input_limit: kyubi_config::bootstrap_policy()
            .unwrap()
            .runtime
            .runtime_input_max_bytes,
    }
}

#[test]
fn appearance_declaration_and_export_fit_the_shared_whole_form_budget() {
    let owner = owner();
    let model = kyubi_adapter_contract::connection_setup::SetupDeclaration {
        format_version: kyubi_adapter_contract::connection_setup::DECLARATION_VERSION,
        adapter: owner.declaration().unwrap(),
    };
    let bytes = toml::to_string(&model).unwrap();
    let declaration =
        kyubi_config::setup::declaration_toml(bytes.as_bytes(), owner.input_limit).unwrap();
    let document = kyubi_config::setup::DraftDocument::new(&declaration).unwrap();
    assert!(document.encode(owner.input_limit).is_ok());
}

#[test]
fn appearance_file_and_form_share_validation_revision_and_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tui.toml");
    let owner = owner();
    let opening = FileEdit::open(path.clone(), owner.input_limit).unwrap();
    assert_eq!(opening.revision, "absent");
    let mut draft = owner.read(&opening.document).unwrap();
    draft
        .values
        .insert("colors__ingress".into(), "[1, 2, 3]".into());
    draft.values.insert("wordmark".into(), "Plant Kyubi".into());
    let (candidate, digest) = opening.review(&owner, &draft).unwrap();
    assert!(!path.exists(), "review must not create the authority");
    assert_eq!(
        appearance::parse(&candidate).unwrap().colors.ingress,
        [1, 2, 3]
    );
    opening.confirm(&owner, &draft, "wrong-review").unwrap_err();
    assert!(!path.exists());
    opening.confirm(&owner, &draft, &digest).unwrap();
    let reopened = FileEdit::open(path.clone(), owner.input_limit).unwrap();
    assert_eq!(owner.read(&reopened.document).unwrap(), draft);
    assert!(
        opening
            .review(&owner, &draft)
            .unwrap_err()
            .contains("changed")
    );
    let bytes = std::fs::read(&path).unwrap();
    draft
        .values
        .insert("colors__ingress".into(), "[256, 2, 3]".into());
    assert!(reopened.review(&owner, &draft).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn appearance_invalid_existing_files_never_fall_back_and_legacy_values_survive() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tui.toml");
    let owner = owner();
    let legacy = appearance::DEFAULTS
        .split("[semantic]")
        .next()
        .unwrap()
        .replace("Kyubi", "Custom plant");
    std::fs::write(&path, &legacy).unwrap();
    let edit = FileEdit::open(path.clone(), owner.input_limit).unwrap();
    let model = appearance::parse(&edit.document).unwrap();
    assert_eq!(model.wordmark, "Custom plant");
    assert!(model.semantic.is_some());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), legacy);
    std::fs::write(&path, "not = [valid").unwrap();
    assert!(FileEdit::open(path.clone(), owner.input_limit).is_err());
    std::fs::write(&path, appearance::DEFAULTS.replace("Kyubi", "bad\\nlabel")).unwrap();
    assert!(FileEdit::open(path, owner.input_limit).is_err());
}

#[test]
fn appearance_cooperating_writer_and_pending_evidence_are_not_overwritten() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tui.toml");
    let owner = owner();
    let edit = FileEdit::open(path.clone(), owner.input_limit).unwrap();
    let draft = owner.read(&edit.document).unwrap();
    let (_, digest) = edit.review(&owner, &draft).unwrap();
    let lease = kyubi_fs::FileLease::acquire(&path).unwrap();
    assert!(
        edit.confirm(&owner, &draft, &digest)
            .unwrap_err()
            .contains("another writer")
    );
    drop(lease);
    let pending = path.with_extension("toml.pending");
    std::fs::write(&pending, "existing evidence").unwrap();
    assert!(edit.confirm(&owner, &draft, &digest).is_err());
    assert_eq!(
        std::fs::read_to_string(&pending).unwrap(),
        "existing evidence"
    );
    assert!(!path.exists());
}
