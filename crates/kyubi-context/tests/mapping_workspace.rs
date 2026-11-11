//! Shared draft behaviour without a PLC, runtime, file serializer or terminal.
#![allow(clippy::unwrap_used)]
use kyubi_context::mapping_asset::AssetKey;
use kyubi_context::mapping_review::{ReviewFilter, ReviewSession, approval_counts};
use kyubi_context::mapping_revision::ExportMetadata;
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context::mapping_workspace::*;
use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};

fn channel(unit: &str, signal: &str) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("batch-plc").unwrap(),
        adapter: "fixture-a".into(),
        address: ChannelAddress::new(format!("nsu=urn:batch;s={unit}.{signal}")).unwrap(),
        encoding: PayloadEncoding::F64Be,
    }
}
fn row(source: &SourceChannel, unit: &str, signal: &str) -> RawMappingRow {
    RawMappingRow {
        row: 2,
        device: source.device.to_string(),
        address: source.address.to_string(),
        equipment: "tk-201".into(),
        signal: signal.into(),
        equipment_class: "tank".into(),
        status: "suggested".into(),
        ..Default::default()
    }
    .with_cells([
        ("site", "pbg".into()),
        ("area", "mixing".into()),
        ("unit", unit.into()),
    ])
}
fn base() -> WorkspaceBase {
    WorkspaceBase {
        mapping: ExportMetadata {
            base_digest: "none".into(),
            captured_at: "2026-11-03 00:00 UTC".into(),
        },
        collection_digest: "a".repeat(64),
    }
}
fn workspace(configured: Vec<SourceChannel>) -> MappingWorkspace {
    let channels = vec![
        channel("u200", "level"),
        channel("u200", "temperature"),
        channel("u300", "level"),
    ];
    let rows = vec![
        row(&channels[0], "u200", "level"),
        row(&channels[1], "u200", "temperature"),
        row(&channels[2], "u300", "level"),
    ];
    MappingWorkspace::new(
        ReviewSession::new(rows, vec![], schema_fixture::schema()),
        channels,
        configured,
        base(),
    )
    .unwrap()
}
fn revision(workspace: &MappingWorkspace) -> WorkspaceRevision {
    workspace
        .prepare_context(&schema_fixture::engine(&["isa95"]))
        .unwrap()
}
fn all() -> ReviewFilter {
    ReviewFilter::default()
}

#[test]
fn collection_and_answers_are_independent_in_both_directions() {
    let mut w = workspace(vec![]);
    w.select_filtered(&all());
    assert_eq!(w.collect_selected(true), 3);
    assert_eq!(w.review().counts().yes, 0);
    let pending = revision(&w);
    assert_eq!(pending.collection.len(), 3);
    assert!(pending.publishable.is_empty());
    w.answer_selected(MappingStatus::Confirmed);
    let mapped = revision(&w);
    assert_eq!(mapped.mapping.mapped, 3);
    assert_eq!(mapped.publishable.len(), 3);
    assert_eq!(approval_counts(w.review()), (0, 0, 3));
    w.answer_selected(MappingStatus::Ignore);
    assert_eq!(revision(&w).collection.len(), 3);
    assert!(revision(&w).publishable.is_empty());
    w.answer_selected(MappingStatus::Confirmed);
    w.collect_selected(false);
    let disabled = revision(&w);
    assert_eq!(disabled.mapping.mapped, 3);
    assert!(disabled.collection.is_empty());
    assert!(disabled.publishable.is_empty());
}

#[test]
fn full_equipment_identity_keeps_second_line_out_of_bulk_edits() {
    let mut w = workspace(vec![]);
    let asset = AssetKey::of(
        &row(&channel("u200", "level"), "u200", "level"),
        &schema_fixture::schema(),
    )
    .unwrap();
    w.select_equipment(&DeviceId::new("batch-plc").unwrap(), &asset);
    assert_eq!(w.selected().len(), 2);
    assert_eq!(
        w.edit_selected(SharedField::new("area", "Area"), "salts"),
        2
    );
    assert_eq!(
        w.edit_selected(SharedField::new("unit", "Process unit"), "u250"),
        2
    );
    assert_eq!(
        w.edit_selected(SharedField::new("site", "Site"), "site-b"),
        2
    );
    assert_eq!(
        w.edit_selected(
            SharedField::new("equipment_class", "Machine type"),
            "vessel"
        ),
        2
    );
    // Selection remains attached to source identities after changing place.
    w.answer_selected(MappingStatus::Confirmed);
    w.collect_selected(true);
    let snapshot = revision(&w);
    assert_eq!(snapshot.mapping.mapped, 2);
    assert_eq!(snapshot.collection.len(), 2);
    assert_eq!(snapshot.mapping.rows[0].signal, "level");
    assert_eq!(snapshot.mapping.rows[1].signal, "temperature");
    assert_eq!(snapshot.mapping.rows[2].cell("area"), "mixing");
    assert_eq!(snapshot.mapping.rows[2].cell("unit"), "u300");
    assert_eq!(snapshot.mapping.rows[2].status, "suggested");
}

#[test]
fn explicit_filtered_selection_does_not_expand_when_answers_change() {
    let mut w = workspace(vec![]);
    w.select_filtered(&ReviewFilter {
        text: Some("u200".into()),
        ..Default::default()
    });
    assert_eq!(w.selected().len(), 2);
    w.answer_selected(MappingStatus::Ignore);
    w.collect_selected(true);
    assert_eq!(revision(&w).collection.len(), 2);
    w.select_filtered(&ReviewFilter {
        status: Some(MappingStatus::Suggested),
        ..Default::default()
    });
    assert_eq!(w.selected().len(), 1);
    w.answer_selected(MappingStatus::Confirmed);
    assert_eq!(revision(&w).mapping.mapped, 1);
    assert!(revision(&w).publishable.is_empty());
}

#[test]
fn invalid_single_selection_is_atomic_and_same_address_other_device_is_not_selected() {
    let mut w = workspace(vec![]);
    let key = SignalKey::of(&channel("u200", "level"));
    w.select(key.clone(), true).unwrap();
    let mut foreign = key.clone();
    foreign.device = DeviceId::new("other-plc").unwrap();
    assert!(matches!(
        w.select(foreign, true),
        Err(WorkspaceError::UnknownSource(_))
    ));
    assert_eq!(w.selected().len(), 1);
    w.select(key, false).unwrap();
    assert_eq!(w.collect_selected(true), 0);
    assert_eq!(
        w.edit_selected(SharedField::new("area", "Area"), "wrong"),
        0
    );
    assert_eq!(w.answer_selected(MappingStatus::Confirmed), 0);
}

#[test]
fn partial_discovery_preserves_existing_unseen_collection() {
    let old = channel("u400", "pressure");
    let mut w = workspace(vec![old.clone()]);
    assert!(!w.was_discovered(&SignalKey::of(&old)));
    assert!(w.is_collected(&SignalKey::of(&old)));
    w.select_filtered(&all());
    w.collect_selected(true);
    let proposed = revision(&w);
    assert_eq!(proposed.collection.len(), 4);
    assert_eq!(proposed.collection_changes.enabled.len(), 3);
    assert!(proposed.collection_changes.disabled.is_empty());
    assert!(proposed.collection.contains(&old));
}

#[test]
fn collection_diff_and_base_travel_with_same_mapping_snapshot() {
    let level = channel("u200", "level");
    let mut w = workspace(vec![level.clone()]);
    w.select(SignalKey::of(&level), true).unwrap();
    w.collect_selected(false);
    w.answer_selected(MappingStatus::Confirmed);
    let before = revision(&w);
    assert_eq!(before.base, base());
    assert_eq!(before.collection_changes.disabled, vec![level]);
    assert_eq!(before.mapping.changes.added.len(), 1);
    assert!(before.publishable.is_empty());
    w.collect_selected(true);
    // The prior candidate is immutable, even as the draft evolves.
    assert!(before.collection.is_empty());
    let after = revision(&w);
    assert!(after.collection_changes.enabled.is_empty());
    assert!(after.collection_changes.disabled.is_empty());
    assert_eq!(after.publishable.len(), 1);
}

#[test]
fn malformed_bases_duplicates_unknown_rows_and_encoding_conflicts_are_refused() {
    let source = channel("u200", "level");
    let review = || {
        ReviewSession::new(
            vec![row(&source, "u200", "level")],
            vec![],
            schema_fixture::schema(),
        )
    };
    let mut bad = base();
    bad.collection_digest = "old".into();
    assert!(matches!(
        MappingWorkspace::new(review(), vec![source.clone()], vec![], bad),
        Err(WorkspaceError::InvalidBase)
    ));
    let mut bad = base();
    bad.mapping.captured_at.clear();
    assert!(matches!(
        MappingWorkspace::new(review(), vec![source.clone()], vec![], bad),
        Err(WorkspaceError::InvalidBase)
    ));
    assert!(matches!(
        MappingWorkspace::new(
            review(),
            vec![source.clone(), source.clone()],
            vec![],
            base()
        ),
        Err(WorkspaceError::DuplicateSource(_))
    ));
    assert!(matches!(
        MappingWorkspace::new(review(), vec![], vec![], base()),
        Err(WorkspaceError::UnknownSource(_))
    ));
    let mut changed = source.clone();
    changed.encoding = PayloadEncoding::I32Be;
    assert!(matches!(
        MappingWorkspace::new(review(), vec![changed], vec![source.clone()], base()),
        Err(WorkspaceError::DuplicateSource(_))
    ));
    let duplicate = ReviewSession::new(
        vec![row(&source, "u200", "level"); 2],
        vec![],
        schema_fixture::schema(),
    );
    assert!(matches!(
        MappingWorkspace::new(duplicate, vec![source], vec![], base()),
        Err(WorkspaceError::DuplicateSource(_))
    ));
}

#[test]
fn shared_validation_rejects_invalid_yes_rows_but_allows_unresolved_collection() {
    let mut w = workspace(vec![]);
    w.select_filtered(&all());
    w.edit_selected(SharedField::new("area", "Area"), "");
    w.collect_selected(true);
    assert_eq!(revision(&w).collection.len(), 3);
    w.answer_selected(MappingStatus::Confirmed);
    assert!(matches!(
        w.prepare_context(&schema_fixture::engine(&["isa95"])),
        Err(WorkspaceError::InvalidMapping(_))
    ));
}

#[test]
fn thirty_signal_two_line_review_keeps_uncertain_data_collected() {
    let mut sources = Vec::new();
    let mut rows = Vec::new();
    for unit in ["u200", "u300"] {
        for signal in (0..13)
            .map(|i| format!("signal-{i}"))
            .chain(["channel07".into(), "spare".into()])
        {
            let source = channel(unit, &signal);
            rows.push(row(&source, unit, &signal));
            sources.push(source);
        }
    }
    let mut w = MappingWorkspace::new(
        ReviewSession::new(rows, vec![], schema_fixture::schema()),
        sources,
        vec![],
        base(),
    )
    .unwrap();
    w.select_filtered(&all());
    assert_eq!(w.collect_selected(true), 30);
    for unit in ["u200", "u300"] {
        w.select_filtered(&ReviewFilter {
            text: Some(unit.into()),
            ..Default::default()
        });
        assert_eq!(w.selected().len(), 15);
        w.answer_selected(MappingStatus::Confirmed);
    }
    w.select_filtered(&ReviewFilter {
        text: Some("channel07".into()),
        ..Default::default()
    });
    w.answer_selected(MappingStatus::Suggested);
    w.select_filtered(&ReviewFilter {
        text: Some("spare".into()),
        ..Default::default()
    });
    w.answer_selected(MappingStatus::Ignore);
    let proposed = revision(&w);
    assert_eq!(proposed.collection.len(), 30);
    assert_eq!(proposed.collection_changes.enabled.len(), 30);
    assert_eq!(proposed.mapping.mapped, 26);
    assert_eq!(proposed.publishable.len(), 26);
    assert_eq!(w.review().counts().not_sure, 2);
    assert_eq!(w.review().counts().no, 2);
}

#[test]
fn shared_form_keeps_mixed_values_and_applies_equipment_and_place_once_without_approving() {
    let mut w = workspace(vec![]);
    w.select_filtered(&ReviewFilter::default());
    let before = w.review().snapshot().rows;
    let plan = w
        .preview_shared_edits(vec![
            SharedChange {
                field: SharedField::new("site", "Site"),
                edit: FieldEdit::Keep,
            },
            SharedChange {
                field: SharedField::new("unit", "Process unit"),
                edit: FieldEdit::Keep,
            },
            SharedChange {
                field: SharedField::new("area", "Area"),
                edit: FieldEdit::Set("simulation".into()),
            },
            SharedChange {
                field: SharedField::new("equipment", "Equipment"),
                edit: FieldEdit::Set("opc-simulator".into()),
            },
            SharedChange {
                field: SharedField::new("equipment_class", "Machine type"),
                edit: FieldEdit::Clear,
            },
        ])
        .unwrap();
    assert_eq!(w.review().snapshot().rows, before);
    assert_eq!(w.accept_shared_edits(&plan).unwrap(), 3);
    for (old, new) in before.iter().zip(w.review().entries()) {
        assert_eq!(new.row.cell("unit"), old.cell("unit"));
        assert_eq!(new.row.cell("site"), old.cell("site"));
        assert_eq!(new.row.address, old.address);
        assert_eq!(new.row.signal, old.signal);
        assert_eq!(new.row.cell("area"), "simulation");
        assert_eq!(new.row.equipment, "opc-simulator");
        assert!(new.row.equipment_class.is_empty());
        assert_eq!(new.status(), MappingStatus::Suggested);
    }
    assert!(w.collection().is_empty());
}
#[test]
fn shared_form_refuses_empty_sets_duplicates_and_stale_selection_or_rows_atomically() {
    let mut w = workspace(vec![]);
    w.select_filtered(&ReviewFilter::default());
    let change = || SharedChange {
        field: SharedField::new("equipment", "Equipment"),
        edit: FieldEdit::Set("demo".into()),
    };
    assert_eq!(
        w.preview_shared_edits(vec![]).unwrap_err(),
        SharedEditError::NoChanges
    );
    assert_eq!(
        w.preview_shared_edits(vec![SharedChange {
            field: SharedField::new("area", "Area"),
            edit: FieldEdit::Set(" ".into())
        }])
        .unwrap_err(),
        SharedEditError::EmptyValue
    );
    assert_eq!(
        w.preview_shared_edits(vec![change(), change()])
            .unwrap_err(),
        SharedEditError::DuplicateField
    );
    let plan = w.preview_shared_edits(vec![change()]).unwrap();
    w.clear_selection();
    assert_eq!(w.accept_shared_edits(&plan), Err(SharedEditError::Stale));
    w.select_filtered(&ReviewFilter::default());
    w.edit_selected(SharedField::new("area", "Area"), "edited-after-preview");
    let before = w.review().snapshot().rows;
    assert_eq!(w.accept_shared_edits(&plan), Err(SharedEditError::Stale));
    assert_eq!(w.review().snapshot().rows, before);
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
