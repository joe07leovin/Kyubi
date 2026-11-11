//! Versioned workspace extension; existing workbook cells keep their vocabulary.
#![allow(clippy::unwrap_used)]
use kyubi_context::mapping_rules::RawMappingRow;
use kyubi_mapping_xlsx::workspace::{CollectionChoice, WorkspaceBook};
use kyubi_mapping_xlsx::{AllowedValues, WorkbookData, read_workbook, write_workbook};
fn data() -> WorkbookData {
    WorkbookData {
        rows: vec![
            RawMappingRow {
                row: 2,
                device: "plc".into(),
                address: "nsu=urn:line;s=A".into(),
                equipment: "tk-201".into(),
                signal: "level".into(),
                status: "suggested".into(),
                ..Default::default()
            }
            .with_cells([
                ("site", "pbg".into()),
                ("area", "mixing".into()),
                ("unit", "u200".into()),
            ]),
        ],
        ..Default::default()
    }
}
#[test]
fn workspace_extension_roundtrips_large_unicode_context_without_changing_legacy_books() {
    let schema = schema_fixture::schema();
    let allowed = AllowedValues::default();
    let mut data = data();
    let legacy = write_workbook(&schema, &data, &allowed).unwrap();
    assert!(read_workbook(&schema, &legacy).unwrap().workspace.is_none());
    let context = "  温🌡度 \n".repeat(12000);
    let book = WorkspaceBook {
        collection_base: "a".repeat(64),
        draft_digest: "b".repeat(64),
        context,
        collection: vec![CollectionChoice {
            device: "plc".into(),
            address: "nsu=urn:line;s=A".into(),
            enabled: false,
        }],
    };
    data.workspace = Some(book.clone());
    let bytes = write_workbook(&schema, &data, &allowed).unwrap();
    let back = read_workbook(&schema, &bytes).unwrap();
    assert_eq!(back.workspace, Some(book));
    assert_eq!(back.rows[0].status, "suggested");
}
#[test]
fn invalid_or_duplicate_collection_decisions_cannot_be_written_as_valid_workspace() {
    let mut data = data();
    let mut book = WorkspaceBook {
        collection_base: "a".repeat(64),
        draft_digest: "b".repeat(64),
        context: "context".into(),
        collection: vec![],
    };
    data.workspace = Some(book.clone());
    assert!(write_workbook(&schema_fixture::schema(), &data, &AllowedValues::default()).is_err());
    book.collection = vec![
        CollectionChoice {
            device: "plc".into(),
            address: "nsu=urn:line;s=A".into(),
            enabled: true
        };
        2
    ];
    data.workspace = Some(book);
    assert!(write_workbook(&schema_fixture::schema(), &data, &AllowedValues::default()).is_err());
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
