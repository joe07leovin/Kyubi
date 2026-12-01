//! A relation people confirmed between two machines ("feeds") reaches a SQL output as a row of
//! the pack's relation table, its endpoints the two machines' rows; a link the packs do not
//! declare reaches nothing.
#![allow(clippy::unwrap_used)]
use kyubi_context::RawMappingRow;
use kyubi_context::context_mapping::{ConfirmedLink, node_identity, snapshot_with_links};
use kyubi_context::schema_pack::{Catalog, Selection};
use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
use kyubi_sql_sink::layout::Layout;
use std::num::NonZeroUsize;
use std::path::Path;

#[test]
fn a_confirmed_feeds_link_is_a_row_of_the_flow_table_and_an_undeclared_one_is_not() {
    let budget = NonZeroUsize::new(1_000_000).unwrap();
    let catalog = Catalog::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema"),
        budget,
    )
    .unwrap();
    let engine = catalog
        .select(&Selection {
            packs: vec!["isa95".into()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        engine.links()["feeds"].back,
        "fed by",
        "the words are pack data"
    );
    let levels: Vec<String> = engine
        .pack
        .levels
        .as_deref()
        .unwrap()
        .iter()
        .map(|l| l.id.clone())
        .collect();
    let owner = engine.pack.owner_level.clone().unwrap();
    let mut channels = Vec::new();
    let mut rows = Vec::new();
    let mut paths = Vec::new();
    for (machine, address) in [("pump-1", "a1"), ("tank-2", "a2")] {
        let mut row = RawMappingRow {
            device: "d".into(),
            address: address.into(),
            status: "confirmed".into(),
            ..Default::default()
        };
        let mut path = Vec::new();
        for level in &levels {
            let value = if *level == owner { machine } else { "x" };
            row.set_cell(level, value.into());
            if path
                .last()
                .is_none_or(|(l, _): &(String, String)| *l != owner)
            {
                path.push((level.clone(), value.to_owned()));
            }
        }
        rows.push(row);
        paths.push(path);
        channels.push(SourceChannel {
            device: DeviceId::new("d").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new(address).unwrap(),
            encoding: PayloadEncoding::Bytes,
        });
    }
    let link = |relation: &str| ConfirmedLink {
        relation: relation.into(),
        from: paths[0].clone(),
        to: paths[1].clone(),
    };
    let snapshot = snapshot_with_links(
        &engine,
        &channels,
        &rows,
        &[link("feeds"), link("pours into")],
        "v1".into(),
        1000,
    )
    .unwrap();
    let flows: Vec<_> = snapshot
        .things
        .iter()
        .filter(|t| t.entity == "flow")
        .collect();
    assert_eq!(
        flows.len(),
        1,
        "only the declared link: {:?}",
        snapshot.things
    );
    let (pump, tank) = (node_identity(&paths[0]), node_identity(&paths[1]));
    assert_eq!(flows[0].fields["upstream"].as_deref(), Some(pump.as_str()));
    assert_eq!(
        flows[0].fields["downstream"].as_deref(),
        Some(tank.as_str())
    );
    // The SQL output's derived layout has a flow table, and the link is its row.
    let layout = Layout::parse(include_str!("../layouts/context.toml")).unwrap();
    let tables = layout.project(&snapshot.schema).unwrap().context;
    let table = tables.iter().find(|t| t.entity == "flow").unwrap();
    assert_eq!(table.references["upstream"], "asset");
    // The format writes the link as one model row of the flow type, holding both ends.
    let model = kyubi_clr::writer::matrix::model_of("readable-row@6", &snapshot).unwrap();
    let held: Vec<_> = model
        .current()
        .iter()
        .filter(|m| m.entity() == table.entity)
        .collect();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].text("upstream"), Some(pump.as_str()));
    assert_eq!(held[0].text("downstream"), Some(tank.as_str()));
}

/// Words every SQL dialect reserves; a column named so breaks a SQL output's table.
const SQL_WORDS: [&str; 24] = [
    "all",
    "and",
    "as",
    "by",
    "check",
    "column",
    "create",
    "default",
    "from",
    "group",
    "in",
    "index",
    "key",
    "not",
    "null",
    "or",
    "order",
    "primary",
    "references",
    "select",
    "table",
    "to",
    "user",
    "where",
];

#[test]
fn no_shipped_schema_pack_names_a_column_with_a_sql_word() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let pack: kyubi_context::schema_pack::SchemaPack =
            toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for (entity, definition) in &pack.shape {
            for attribute in definition.attributes.keys() {
                assert!(
                    !SQL_WORDS.contains(&attribute.to_ascii_lowercase().as_str()),
                    "{}: {entity}.{attribute} is a SQL word",
                    path.display()
                );
            }
        }
    }
}
