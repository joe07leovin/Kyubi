//! Equipment patterns propose roles, never approvals, addresses or collection.
#![allow(clippy::unwrap_used)]
use kyubi_context::mapping_review::ReviewSession;
use kyubi_context::mapping_revision::ExportMetadata;
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context::mapping_template::*;
use kyubi_context::mapping_workspace::*;
use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
fn workspace() -> MappingWorkspace {
    let channels = (0..4)
        .map(|i| SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new(format!("nsu=urn:line;s={i}")).unwrap(),
            encoding: PayloadEncoding::F64Be,
        })
        .collect::<Vec<_>>();
    let rows = channels
        .iter()
        .enumerate()
        .map(|(i, c)| {
            RawMappingRow {
                row: i + 2,
                device: c.device.to_string(),
                address: c.address.to_string(),
                equipment: "tk-201".into(),
                equipment_class: "tank".into(),
                signal: if i % 2 == 0 { "level" } else { "temperature" }.into(),
                signal_property: if i % 2 == 0 { "level" } else { "temperature" }.into(),
                uom: if i % 2 == 0 { "m" } else { "degC" }.into(),
                status: if i < 2 { "confirmed" } else { "suggested" }.into(),
                ..Default::default()
            }
            .with_cells([
                ("site", "pbg".into()),
                ("area", "mixing".into()),
                ("unit", if i < 2 { "u200" } else { "u300" }.into()),
            ])
        })
        .collect();
    MappingWorkspace::new(
        ReviewSession::new(rows, vec![], schema_fixture::schema()),
        channels,
        vec![],
        WorkspaceBase {
            mapping: ExportMetadata {
                base_digest: "none".into(),
                captured_at: "2026-11-03 00:00 UTC".into(),
            },
            collection_digest: "a".repeat(64),
        },
    )
    .unwrap()
}
fn key(w: &MappingWorkspace, i: usize) -> SignalKey {
    SignalKey::of_row(&w.review().entries()[i].row).unwrap()
}
#[test]
fn reviewed_pattern_binds_second_line_without_copying_place_ids_or_approvals() {
    let mut w = workspace();
    let template = capture(&w, &key(&w, 0), "tank-v1").unwrap();
    assert_eq!(template.fields.len(), 2);
    let target = key(&w, 2);
    w.edit_row(&target, RowField::new("signal", "Signal"), "unknown-level")
        .unwrap();
    let collection = w.collection();
    let source = w.review().snapshot().rows[..2].to_vec();
    let proposal = propose(&w, &template, &target).unwrap();
    assert_eq!(
        proposal
            .matches
            .iter()
            .filter(|m| matches!(m.outcome, TemplateOutcome::Match(_)))
            .count(),
        2
    );
    assert_eq!(w.accept_template(&proposal).unwrap(), 2);
    let rows = w.review().snapshot().rows;
    assert_eq!(&rows[..2], source.as_slice());
    assert_eq!(rows[2].signal, "level");
    assert_eq!(rows[2].cell("unit"), "u300");
    assert_eq!(rows[2].equipment, "tk-201");
    assert_eq!(rows[2].address, target.address.as_str());
    assert_eq!(rows[2].status, "suggested");
    assert_eq!(w.review().counts().yes, 2);
    assert_eq!(w.collection(), collection);
}
#[test]
fn reviewed_target_no_and_conflicting_units_are_never_overwritten() {
    let mut w = workspace();
    let template = capture(&w, &key(&w, 0), "tank").unwrap();
    let target = key(&w, 2);
    let other = key(&w, 3);
    w.answer_row(&target, MappingStatus::Ignore).unwrap();
    w.edit_row(&other, RowField::new("uom", "Eng. units"), "degF")
        .unwrap();
    let before = w.review().snapshot().rows;
    let proposal = propose(&w, &template, &target).unwrap();
    assert!(matches!(
        proposal.matches[0].outcome,
        TemplateOutcome::Reviewed(_)
    ));
    assert!(matches!(
        proposal.matches[1].outcome,
        TemplateOutcome::Incompatible(_)
    ));
    assert_eq!(w.accept_template(&proposal).unwrap(), 0);
    assert_eq!(w.review().snapshot().rows, before);
}
#[test]
fn missing_and_ambiguous_roles_stay_explicit_and_one_tag_cannot_fill_two_fields() {
    let mut w = workspace();
    let mut template = capture(&w, &key(&w, 0), "tank").unwrap();
    let target = key(&w, 2);
    let other = key(&w, 3);
    w.edit_row(&target, RowField::new("signal", "Signal"), "x")
        .unwrap();
    w.edit_row(&other, RowField::new("signal", "Signal"), "y")
        .unwrap();
    w.edit_row(
        &other,
        RowField::new("signal_property", "Measures"),
        "level",
    )
    .unwrap();
    let proposal = propose(&w, &template, &target).unwrap();
    assert!(matches!(
        proposal.matches[0].outcome,
        TemplateOutcome::Ambiguous(_)
    ));
    assert!(matches!(
        proposal.matches[1].outcome,
        TemplateOutcome::Missing
    ));
    assert_eq!(w.accept_template(&proposal).unwrap(), 0);
    w.edit_row(
        &other,
        RowField::new("signal_property", "Measures"),
        "other",
    )
    .unwrap();
    template.fields[0].signal = "field-a".into();
    template.fields[1] = template.fields[0].clone();
    template.fields[1].signal = "field-b".into();
    let proposal = propose(&w, &template, &target).unwrap();
    assert!(
        proposal
            .matches
            .iter()
            .all(|m| matches!(m.outcome, TemplateOutcome::Ambiguous(_)))
    );
    assert_eq!(w.accept_template(&proposal).unwrap(), 0);
}
#[test]
fn stale_preview_is_refused_atomically_and_capture_ignores_unreviewed_fields() {
    let mut w = workspace();
    let source = key(&w, 1);
    w.answer_row(&source, MappingStatus::Suggested).unwrap();
    let one = capture(&w, &key(&w, 0), "one").unwrap();
    assert_eq!(one.fields.len(), 1);
    w.answer_row(&source, MappingStatus::Confirmed).unwrap();
    let full = capture(&w, &key(&w, 0), "full").unwrap();
    let target = key(&w, 2);
    let proposal = propose(&w, &full, &target).unwrap();
    w.edit_row(
        &target,
        RowField::new("signal", "Signal"),
        "edited-after-preview",
    )
    .unwrap();
    let before = w.review().snapshot().rows;
    assert!(matches!(
        w.accept_template(&proposal),
        Err(TemplateError::Stale(_))
    ));
    assert_eq!(w.review().snapshot().rows, before);
}
#[test]
fn invalid_or_overlarge_patterns_are_refused() {
    let w = workspace();
    let mut template = capture(&w, &key(&w, 0), "tank").unwrap();
    template.fields = vec![template.fields[0].clone(); 257];
    assert!(template.validate().is_err());
    assert!(capture(&w, &key(&w, 0), "").is_err());
}

#[test]
fn ten_thousand_catalog_rows_keep_selection_and_pattern_scoped_to_one_equipment() {
    let mut sources = Vec::new();
    let mut rows = Vec::new();
    for i in 0..10000 {
        let unit = format!("u{}", i / 2);
        let name = if i % 2 == 0 { "level" } else { "temperature" };
        let source = SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new(format!("nsu=urn:line;s={unit}.{name}")).unwrap(),
            encoding: PayloadEncoding::F64Be,
        };
        rows.push(
            RawMappingRow {
                row: i + 2,
                device: "plc".into(),
                address: source.address.to_string(),
                equipment: "tk-201".into(),
                equipment_class: "tank".into(),
                signal: name.into(),
                signal_property: name.into(),
                status: if i < 2 { "confirmed" } else { "suggested" }.into(),
                ..Default::default()
            }
            .with_cells([
                ("site", "pbg".into()),
                ("area", "mixing".into()),
                ("unit", unit),
            ]),
        );
        sources.push(source);
    }
    let mut w = MappingWorkspace::new(
        ReviewSession::new(rows, vec![], schema_fixture::schema()),
        sources,
        vec![],
        WorkspaceBase {
            mapping: ExportMetadata {
                base_digest: "none".into(),
                captured_at: "2026-11-03".into(),
            },
            collection_digest: "a".repeat(64),
        },
    )
    .unwrap();
    let pattern = capture(&w, &key(&w, 0), "tank").unwrap();
    let target = key(&w, 9998);
    let proposal = propose(&w, &pattern, &target).unwrap();
    assert_eq!(w.accept_template(&proposal).unwrap(), 2);
    w.select_filtered(&kyubi_context::mapping_review::ReviewFilter {
        text: Some("u4999".into()),
        ..Default::default()
    });
    assert_eq!(w.selected().len(), 2);
    assert_eq!(w.collect_selected(true), 2);
    assert_eq!(w.review().entries().len(), 10000);
    assert_eq!(w.review().counts().yes, 2);
    assert_eq!(w.review().counts().not_sure, 9998);
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
