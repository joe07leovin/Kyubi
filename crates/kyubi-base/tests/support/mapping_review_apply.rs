//! Cross-component regression: session -> real apply transaction -> import -> model.
use super::*;
use kyubi_context::mapping_review::ReviewSession;
use kyubi_context::ports::DraftSave;
use kyubi_context_contract::context_audit::MappingApply;
use kyubi_mapping_csv::write_mapping;
use kyubi_tui::app::{DraftContext, Screen};
use std::sync::{Arc, Mutex};

struct Capture {
    inner: BinMappingApply,
    change: Arc<Mutex<Option<MappingChange>>>,
}
impl MappingApply for Capture {
    fn apply(
        &self,
        bytes: &[u8],
        base: &str,
        change: MappingChange,
    ) -> Result<usize, MappingApplyError> {
        *self.change.lock().unwrap() = Some(change.clone());
        self.inner.apply(bytes, base, change)
    }
}

#[test]
fn reviewed_answers_apply_import_show_and_save_agree() {
    reviewed_mapping_roundtrip("");
    reviewed_mapping_roundtrip("adapter-provided-name");
}

fn reviewed_mapping_roundtrip(tag_name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("channels.toml");
    let state = dir.path().join("state");
    std::fs::write(
        &config,
        crate::context_fixture::with_schema(
            &format!(
                "[edge]\nid='test-edge'\nstate_dir={:?}\n",
                state.to_str().unwrap()
            ),
            &["isa95"],
            &[("enterprise", "test")],
        ),
    )
    .unwrap();
    let store = kyubi_collector::state::store(&config);
    let (report, _) = crate::demo_plant::browse().unwrap();
    let row = RawMappingRow {
        row: 2,
        device: crate::demo_plant::DEVICE.into(),
        address: report.variables[0].node.to_string(),
        tag_name: tag_name.into(),
        display_name: "Human browse label".into(),
        equipment: "tk-001".into(),
        signal: "level".into(),
        status: "suggested".into(),
        confidence: "High".into(),
        ..Default::default()
    }
    .with_cells([
        ("site", "s1".into()),
        ("area", "old".into()),
        ("unit", "u200".into()),
    ]);
    let draft = dir.path().join("draft.csv");
    std::fs::write(
        &draft,
        write_mapping(&schema_fixture::schema(), std::slice::from_ref(&row)).unwrap(),
    )
    .unwrap();
    let meta = std::fs::metadata(&draft).unwrap();
    let captured = Arc::new(Mutex::new(None));
    let mut app = kyubi_tui::App::new_with_context(
        ReviewSession::new(
            vec![row],
            vec![],
            kyubi_collector::channels::Channels::load(&config)
                .unwrap()
                .context
                .mapping_schema()
                .unwrap(),
        ),
        DraftContext {
            open_digest: "none".into(),
            draft_meta: (meta.modified().ok(), meta.len()),
            draft_path: draft.clone(),
            by: Some("tester".into()),
            applier: Box::new(Capture {
                inner: BinMappingApply {
                    config: config.clone(),
                    store: store.clone(),
                    demo: true,
                    edge_name: None,
                },
                change: captured.clone(),
            }),
            saver: Box::new(BinDraftSave(None)),
        },
    );
    app.session.answer(0, MappingStatus::Confirmed);
    app.session.entries_mut()[0]
        .row
        .set_cell("area", "mixing".into());
    app.session.entries_mut()[0]
        .row
        .set_cell("unit", "u300".into());
    let key = |c| {
        crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char(c),
            crossterm::event::KeyModifiers::NONE,
        )
    };
    app.handle_key(key('a'));
    assert!(
        matches!(&app.screen, Screen::Confirm { text } if text.contains("1 rows would be mapped"))
    );
    app.handle_key(key('y'));
    assert!(app.status_message.as_ref().unwrap().contains("Stored 1"));
    let held = kyubi_collector::mapping_bundle::current(&store).unwrap();
    let bytes = std::fs::read(held.mapping).unwrap();
    assert_eq!(
        read_mapping(&schema_fixture::schema(), &bytes).unwrap()[0].status,
        "confirmed"
    );
    assert_eq!(
        read_mapping(&schema_fixture::schema(), &bytes).unwrap()[0].tag_name,
        tag_name
    );
    assert_eq!(
        read_mapping(&schema_fixture::schema(), &bytes).unwrap()[0].display_name,
        "Human browse label"
    );
    let change = captured.lock().unwrap().clone().unwrap();
    assert_eq!(change.approved.row, 1);
    let prepared = BinDraftSave(None).serialize(&app.session).unwrap();
    assert_eq!(bytes, prepared.mapping);
    assert_eq!(
        change,
        prepared.change(change.by.clone(), change.at, "draft.csv".into())
    );
    let import_dir = dir.path().join("import");
    std::fs::create_dir(&import_dir).unwrap();
    let equivalent = import_dir.join("draft.csv");
    std::fs::write(&equivalent, &prepared.draft).unwrap();
    let imported = import_dir.join("mapping.csv");
    crate::commands::mapping_import::run_with_at(
        &config,
        &crate::cli::MappingImportArgs {
            file: equivalent,
            yes: true,
            into: Some(imported.clone()),
            demo_plant: true,
            by: Some("tester".into()),
            edge: None,
            allow_unprotected: true,
        },
        &mut std::io::empty(),
        &mut Vec::new(),
        &mut Vec::new(),
        change.at,
    )
    .unwrap();
    let other = kyubi_collector::mapping_bundle::current(&imported).unwrap();
    assert_eq!(bytes, std::fs::read(other.mapping).unwrap());
    let history = kyubi_collector::mapping_history::last(
        &kyubi_collector::mapping_history::dir_beside(&store),
    )
    .unwrap()
    .unwrap();
    let imported_history = kyubi_collector::mapping_history::last(
        &kyubi_collector::mapping_history::dir_beside(&imported),
    )
    .unwrap()
    .unwrap();
    assert_eq!(history, imported_history);
    assert_eq!(
        history.provenance.as_ref().unwrap().digest,
        kyubi_collector::mapping_commit::digest_of(&bytes)
    );
    let mut out = Vec::new();
    crate::model_show::run_with(
        &config,
        &crate::cli::ModelShowArgs {
            json: false,
            class: None,
        },
        &mut out,
    )
    .unwrap();
    let tree = String::from_utf8(out).unwrap();
    for value in ["tk-001", "level", "mixing", "u300"] {
        assert!(tree.contains(value), "{tree}");
    }
    app.handle_key(key('s'));
    let saved = read_mapping(&schema_fixture::schema(), &std::fs::read(&draft).unwrap()).unwrap();
    let reloaded = ReviewSession::new(saved, vec![], schema_fixture::schema());
    assert_eq!(reloaded.counts().yes, 1);
    assert_eq!(reloaded.entries()[0].row.cell("area"), "mixing");
    assert_eq!(reloaded.entries()[0].row.cell("unit"), "u300");
}

#[test]
fn zero_yes_is_refused_by_ui_and_real_apply() {
    let dir = tempfile::tempdir().unwrap();
    let config = super::tests::write_channels(&dir);
    let store = dir.path().join("mapping.csv");
    let applier = BinMappingApply {
        config,
        store: store.clone(),
        demo: true,
        edge_name: None,
    };
    let bytes = write_mapping(&schema_fixture::schema(), &[]).unwrap();
    assert!(
        matches!(applier.apply(&bytes, "none", super::tests::make_change("draft.csv", 0)), Err(MappingApplyError::Validation(s)) if s == "Nothing to apply")
    );
    let mut app = kyubi_tui::App::new(ReviewSession::new(vec![], vec![], schema_fixture::schema()));
    app.do_apply();
    assert_eq!(app.status_message.as_deref(), Some("Nothing to apply"));
    assert!(!store.exists());
}

use crate::schema_fixture;
