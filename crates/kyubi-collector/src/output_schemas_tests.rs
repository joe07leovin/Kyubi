use super::*;
use kyubi_context_contract::context::{Level, Path as CtxPath, ResolvedContext};

const LAKE: &str = "id = \"data-lake\"\ntitle = \"Data lake\"\ntemplate = \"plants.{site}.{equipment}.{signal}\"\ncase = \"snake\"\nmax_bytes = 64\n";

fn mapping(address: &str, equipment: &str) -> ChannelMapping {
    ChannelMapping {
        device: kyubi_core::DeviceId::new("plc-1").unwrap(),
        address: kyubi_core::ChannelAddress::new(address).unwrap(),
        path: Some(ResolvedContext {
            path: CtxPath::levels(vec![
                Level {
                    id: "site".into(),
                    segment: "Site A".into(),
                },
                Level {
                    id: "equipment".into(),
                    segment: equipment.into(),
                },
            ])
            .unwrap(),
            topic: format!("Site A/{equipment}/Speed"),
            owner: None,
            name: Some("Speed".into()),
            role: None,
            edition: None,
        }),
        display_name: None,
        uom: None,
        uom_ucum: None,
        range: None,
        measure: None,
    }
}

fn row(m: &ChannelMapping) -> MappingRow {
    MappingRow {
        channel: format!("{}/{}", m.device, m.address),
        fields: BTreeMap::from([
            ("device".into(), m.device.to_string()),
            ("address".into(), m.address.to_string()),
            (
                "context".into(),
                serde_json::to_string(m.path.as_ref().unwrap()).unwrap(),
            ),
        ]),
    }
}

/// A site whose definitions log holds the data-lake schema, sealed as a record.
fn site_with(outputs: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid = \"edge-test\"\nstate_dir = {:?}\n",
            dir.path().join("state")
        ),
    )
    .unwrap();
    std::fs::write(
        file(&config),
        format!(
            "[limits]\nschemas = 8\ntext_bytes = 4096\npage_records = 64\n[outputs]\n{outputs}"
        ),
    )
    .unwrap();
    let record = kyubi_core::Record::of(&SchemaDefinition {
        id: "data-lake".into(),
        version: 1,
        text: Some(LAKE.into()),
        by: "anna".into(),
        at_ms: 1,
    })
    .unwrap();
    crate::definitions_log::Writing::definitions(&config)
        .seal(vec![record])
        .unwrap();
    (dir, config)
}

fn topic(row: &MappingRow) -> String {
    serde_json::from_str::<ResolvedContext>(&row.fields["context"])
        .unwrap()
        .topic
}

#[test]
fn an_output_names_signals_in_its_schema_replayed_from_the_log() {
    let (_dir, config) = site_with("uns = \"data-lake\"\n");
    let mappings = [mapping("D:1", "VSD-1"), mapping("D:2", "VSD-2")];
    let prepared = OutputSchemas::prepare(&config, &mappings);
    let rows: Vec<_> = mappings.iter().map(row).collect();
    assert_eq!(
        topic(&prepared.rows("uns", &rows).unwrap()[0]),
        "plants.site_a.vsd_1.speed"
    );
    assert_eq!(
        topic(&prepared.rows("historian", &rows).unwrap()[0]),
        "Site A/VSD-1/Speed"
    );
    let names = prepared.names_for("uns").unwrap();
    assert_eq!(
        names
            .signal("plants.site_a.vsd_2.speed")
            .map(ToString::to_string)
            .as_deref(),
        Some("plc-1/D:2")
    );
}

#[test]
fn an_unknown_schema_or_a_clash_holds_only_its_output_with_the_reason() {
    // Only the output that names it is refused, when it asks for its rows (hole 41): the
    // site's other outputs still prepare.
    let rows = |config: &std::path::Path, mappings: &[ChannelMapping]| {
        let prepared = OutputSchemas::prepare(config, mappings);
        (
            prepared.rows("uns", &[]).unwrap_err().to_string(),
            prepared.rows("another-output", &[]).is_ok(),
        )
    };
    let (_dir, config) = site_with("uns = \"nowhere\"\n");
    let (refused, others) = rows(&config, &[mapping("D:1", "VSD-1")]);
    assert!(refused.contains("nowhere"), "{refused}");
    assert!(others);
    let (_dir, config) = site_with("uns = \"data-lake\"\n");
    let clash = [mapping("D:1", "VSD 1"), mapping("D:2", "VSD-1")];
    let (refused, others) = rows(&config, &clash);
    assert!(others);
    assert!(
        refused.contains("plc-1/D:1") && refused.contains("plc-1/D:2"),
        "{refused}"
    );
    let dir = tempfile::tempdir().unwrap();
    let none = OutputSchemas::prepare(&dir.path().join("channels.toml"), &clash);
    assert!(none.names_for("uns").is_none());
    // Settings that do not read hold every output with why; a log that does not read holds
    // the outputs the settings name. Neither stops the host.
    let (_dir, config) = site_with("uns = \"data-lake\"\n");
    std::fs::write(file(&config), "not = [valid").unwrap();
    let broken = OutputSchemas::prepare(&config, &clash);
    let why = broken.rows("another-output", &[]).unwrap_err().to_string();
    assert!(why.starts_with("output schemas:"), "{why}");
    let (_dir, config) = site_with("uns = \"data-lake\"\n");
    let log = crate::definitions_log::dir(&config);
    std::fs::remove_dir_all(&log).unwrap();
    std::fs::write(&log, "not a log").unwrap();
    let unread = OutputSchemas::prepare(&config, &clash);
    let why = unread.rows("uns", &[]).unwrap_err().to_string();
    assert!(why.starts_with("output uns: schema data-lake:"), "{why}");
    assert!(unread.rows("another-output", &[]).is_ok());
}

#[test]
fn a_change_is_sealed_with_the_next_version_on_its_view_and_a_stale_one_is_refused() {
    let (_dir, config) = site_with("");
    let (kept, _, head) = replay(&config, std::num::NonZeroU32::new(64).unwrap()).unwrap();
    assert_eq!(kept["data-lake"].version, 1);
    let view = view_of(&config, head);
    let oee = LAKE.replace("data-lake", "oee");
    apply(
        &crate::definitions_log::Writing::definitions(&config),
        &view,
        "oee",
        Some(&oee),
        "bob",
        2,
    )
    .unwrap();
    assert_eq!(
        apply(
            &crate::definitions_log::Writing::definitions(&config),
            &view,
            "oee",
            None,
            "bob",
            3
        ),
        Err(ChangeRefused::Stale)
    );
    let (kept, _, head) = replay(&config, std::num::NonZeroU32::new(64).unwrap()).unwrap();
    assert_eq!(kept.len(), 2);
    let view = view_of(&config, head);
    apply(
        &crate::definitions_log::Writing::definitions(&config),
        &view,
        "oee",
        None,
        "bob",
        3,
    )
    .unwrap();
    let (kept, _, head) = replay(&config, std::num::NonZeroU32::new(64).unwrap()).unwrap();
    assert!(!kept.contains_key("oee"));
    // Put again after a removal: the version goes on from the removal.
    let view = view_of(&config, head);
    assert_eq!(
        check(&config, &view, "oee", Some(&oee), "bob", 4)
            .unwrap()
            .version,
        3
    );
    assert!(matches!(
        check(&config, &view, "oee", Some(LAKE), "bob", 4),
        Err(ChangeRefused::Invalid(_))
    ));
    assert_eq!(
        check(&config, &view, "nope", None, "bob", 4),
        Err(ChangeRefused::Unknown("nope".into()))
    );
}
