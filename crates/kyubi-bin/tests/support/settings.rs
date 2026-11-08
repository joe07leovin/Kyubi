#![allow(clippy::unwrap_used)]
use super::*;
use crate::cli::SettingsCommand;

#[test]
fn exported_file_review_import_reopen_and_stale_tui_edit_use_one_authority() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("channels.toml");
    let state = dir.path().join("state");
    std::fs::write(
        &config,
        format!("[edge]\nid = \"settings-test\"\nstate_dir = {:?}\n", state),
    )
    .unwrap();
    let original = std::fs::read(&config).unwrap();
    let initial = load(&config).unwrap();
    let fields = view(initial.clone()).unwrap().fields;
    assert!(
        fields
            .iter()
            .find(|f| f.name == "planning.skew_margin_ms")
            .unwrap()
            .zero_allowed
    );
    assert!(
        !fields
            .iter()
            .find(|f| f.name == "runtime.live_queue")
            .unwrap()
            .zero_allowed
    );
    let file = dir.path().join("settings.toml");
    command(&config, &SettingsCommand::Export { file: file.clone() }).unwrap();
    assert!(command(&config, &SettingsCommand::Export { file: file.clone() }).is_err());
    let (mut document, _) = read_document(&file).unwrap();
    document.policy.inspection.page_records = std::num::NonZeroUsize::new(3).unwrap();
    document.policy.inspection.payload_hex_preview_bytes = std::num::NonZeroUsize::new(7).unwrap();
    document.policy.ui.freshness_ms = std::num::NonZeroU64::new(750).unwrap();
    document.policy.planning.skew_margin_ms = 0;
    document.policy.supervision.control_queue = std::num::NonZeroUsize::new(2).unwrap();
    document.policy.supervision.readiness_poll_ms = std::num::NonZeroU64::new(7).unwrap();
    document.policy.supervision.reap_interval_ms = std::num::NonZeroU64::new(13).unwrap();
    std::fs::write(&file, document.encode().unwrap()).unwrap();
    command(&config, &SettingsCommand::Review { file: file.clone() }).unwrap();
    assert_eq!(load(&config).unwrap(), initial);
    let (_, digest) = read_document(&file).unwrap();
    let reviewed_bytes = std::fs::read(&file).unwrap();
    let mut changed = reviewed_bytes.clone();
    changed.extend_from_slice(b"\n# changed after review\n");
    std::fs::write(&file, changed).unwrap();
    let import = SettingsCommand::Import {
        file: file.clone(),
        review: digest.to_string(),
        by: Some("file-test".into()),
    };
    assert!(
        command(&config, &import)
            .unwrap_err()
            .to_string()
            .contains("changed since review")
    );
    assert_eq!(load(&config).unwrap(), initial);
    std::fs::write(&file, reviewed_bytes).unwrap();
    command(&config, &import).unwrap();
    let next = load(&config).unwrap();
    assert_eq!(next.policy.inspection.page_records.get(), 3);
    assert_eq!(next.policy.inspection.payload_hex_preview_bytes.get(), 7);
    assert_eq!(next.policy.ui.freshness_ms.get(), 750);
    assert_eq!(next.policy.planning.skew_margin_ms, 0);
    assert_eq!(next.policy.supervision.control_queue.get(), 2);
    assert_eq!(next.policy.supervision.readiness_poll_ms.get(), 7);
    assert_eq!(next.policy.supervision.reap_interval_ms.get(), 13);
    assert_eq!(next.parent, Some(initial.revision));
    assert_eq!(next.by.as_str(), "file-test");
    assert!(update(&config, initial.revision, "ui.freshness_ms", 1000, None).is_err());
    assert!(command(&config, &import).is_err());
    assert_eq!(load(&config).unwrap(), next);
    assert_eq!(std::fs::read(&config).unwrap(), original);
    assert!(!state.join("mapping.csv").exists());
}
