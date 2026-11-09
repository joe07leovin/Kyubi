#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::{
    ChannelAddress, DeviceId, PayloadEncoding, Protocol, SourceChannel,
    mapping_review::ReviewSession, mapping_revision::ExportMetadata, mapping_rules::RawMappingRow,
    mapping_schema::MappingSchema, mapping_workspace::WorkspaceBase,
};

fn fixture(count: usize) -> MappingWorkspace {
    let mut sources = Vec::new();
    let mut rows = Vec::new();
    for index in 0..count {
        let source = SourceChannel {
            device: DeviceId::new(format!("source-{}", index % 3)).unwrap(),
            address: ChannelAddress::new(format!("tag-{index}")).unwrap(),
            protocol: Protocol::OpcUa,
            encoding: PayloadEncoding::U32Be,
        };
        rows.push(RawMappingRow {
            device: source.device.to_string(),
            address: source.address.to_string(),
            signal: format!("temperature-{index}"),
            equipment: "Boiler A".into(),
            status: "suggested".into(),
            ..Default::default()
        });
        sources.push(source);
    }
    MappingWorkspace::new(
        ReviewSession::new(rows, vec![], MappingSchema::current()),
        sources,
        vec![],
        WorkspaceBase {
            mapping: ExportMetadata {
                base_digest: "none".into(),
                captured_at: "2026-11-09 00:00 UTC".into(),
            },
            collection_digest: "a".repeat(64),
        },
    )
    .unwrap()
}
#[test]
fn indexed_pages_remain_bounded_across_varied_catalogue_cardinality() {
    let policy = crate::policy::Policy::parse(crate::policy::DEFAULTS).unwrap();
    for count in [128, 4096, 20000] {
        let mut catalogue = Catalogue::new(policy.catalogue_max_bytes.get()).unwrap();
        catalogue.replace(&fixture(count)).unwrap();
        let first = catalogue.query("temperature", 0, 17, 7, None).unwrap();
        assert_eq!(first["total"], count);
        assert_eq!(first["records"].as_array().unwrap().len(), 17);
        assert_eq!(first["revision"], 7);
        let second = catalogue.query("temperature", 17, 17, 7, None).unwrap();
        assert_ne!(
            first["records"][0]["address"],
            second["records"][0]["address"]
        );
        assert_eq!(
            catalogue
                .query("equipment:\"Boiler A\" AND collect:off", 0, 17, 7, None)
                .unwrap()["total"],
            count
        );
        assert_eq!(
            catalogue
                .query("source:\"test' OR 1=1 --\"", 0, 17, 7, None)
                .unwrap()["total"],
            0
        );
    }
}
#[test]
fn query_errors_and_budget_failure_preserve_previous_projection() {
    let policy = crate::policy::Policy::parse(crate::policy::DEFAULTS).unwrap();
    let mut catalogue = Catalogue::new(policy.catalogue_max_bytes.get()).unwrap();
    catalogue.replace(&fixture(3)).unwrap();
    assert!(
        catalogue
            .query("equipment:\"unclosed", 0, 10, 0, None)
            .is_err()
    );
    assert!(catalogue.query("unknown:x", 0, 10, 0, None).is_err());
    assert!(catalogue.query("a OR b", 0, 10, 0, None).is_err());
    catalogue.budget = 1;
    assert!(catalogue.replace(&fixture(4)).is_err());
    assert_eq!(catalogue.query("", 0, 10, 0, None).unwrap()["total"], 3);
    assert!(Catalogue::new(1).is_err());
}

#[test]
fn exact_connection_scope_intersects_search_and_counts_across_pages() {
    let policy = crate::policy::Policy::parse(crate::policy::DEFAULTS).unwrap();
    let mut catalogue = Catalogue::new(policy.catalogue_max_bytes.get()).unwrap();
    catalogue.replace(&fixture(12)).unwrap();
    let first = catalogue
        .query("temperature", 0, 2, 7, Some("source-1"))
        .unwrap();
    assert_eq!(first["total"], 4);
    assert_eq!(first["records"].as_array().unwrap().len(), 2);
    assert!(
        first["records"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["source"] == "source-1")
    );
    let second = catalogue
        .query("temperature", 2, 2, 7, Some("source-1"))
        .unwrap();
    assert_ne!(
        first["records"][0]["address"],
        second["records"][0]["address"]
    );
    for source in [
        "SOURCE-1",
        "source-10",
        "source-1' OR 1=1 --",
        "source-1\" AND collect:off",
    ] {
        assert_eq!(
            catalogue.query("", 0, 2, 7, Some(source)).unwrap()["total"],
            0
        );
    }
    assert_eq!(
        catalogue
            .query("source:source-0", 0, 2, 7, Some("source-1"))
            .unwrap()["total"],
        0
    );
    assert_eq!(catalogue.query("", 0, 2, 7, None).unwrap()["total"], 12);
}
