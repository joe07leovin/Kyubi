//! One contract for every selected schema, including arbitrary company files and no pack.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_context::{
    RawMappingRow,
    schema_pack::{Catalog, Engine, Selection},
};
use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
use std::{num::NonZeroUsize, path::Path};
fn budget() -> NonZeroUsize {
    NonZeroUsize::new(1000000).unwrap()
}
fn catalog() -> Catalog {
    Catalog::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema"),
        budget(),
    )
    .unwrap()
}
fn selection(id: &str) -> Selection {
    Selection {
        packs: vec![id.into()],
        ..Default::default()
    }
}
fn channel(address: &str) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("d").unwrap(),
        adapter: "fixture".into(),
        address: ChannelAddress::new(address).unwrap(),
        encoding: PayloadEncoding::Bytes,
    }
}
fn row(engine: &Engine, address: &str) -> RawMappingRow {
    let mut row = RawMappingRow {
        device: "d".into(),
        address: address.into(),
        status: "confirmed".into(),
        ..Default::default()
    };
    for level in engine.pack.levels.as_deref().unwrap_or_default() {
        row.set_cell(level.field.as_ref().unwrap_or(&level.id), "value".into());
    }
    row
}
fn contract(engine: Engine) {
    let row = row(&engine, "raw/+/#");
    let channel = channel(&row.address);
    let mappings =
        kyubi_context::context_mapping::check(&engine, &[channel], std::slice::from_ref(&row))
            .unwrap();
    let resolved = mappings[0].path.as_ref().unwrap();
    assert_eq!(
        resolved.path.components().len(),
        engine.pack.levels.as_deref().unwrap_or_default().len()
    );
    let schema = engine.mapping_schema().unwrap();
    assert!(!schema.flat_columns().is_empty());
    if engine.pack.levels.as_deref().unwrap_or_default().is_empty() {
        assert_eq!(resolved.path.to_string(), row.address);
    }
    let mut bad = row.clone();
    bad.device = "unknown".into();
    assert!(kyubi_context::context_mapping::check(&engine, &[], &[bad]).is_err());
}
#[test]
fn all_shipped_packs_and_empty_selection_obey_one_contract() {
    let catalog = catalog();
    for id in ["isa95", "isa88", "isa51", "isa95-isa88"] {
        contract(catalog.select(&selection(id)).unwrap());
    }
    contract(Engine::empty(budget()));
    contract(catalog.select(&Selection::default()).unwrap());
    assert!(catalog.select(&selection("unknown")).is_err());
    assert!(catalog.select(&selection("common")).is_err());
}
#[test]
fn company_schema_is_only_data_and_roles_are_scoped_to_declared_level() {
    let dir = tempfile::tempdir().unwrap();
    let mut text = String::from(
        "id='company'\ntopic_template='{plant}/{building}/{line}/{cell}/{station}'\nowner_level='cell'\nmember_template='{station}'\nrole_field='function'\nbatch_at='line'\n[segment]\npattern='[a-z]+'\nmax_bytes=100\nslug=false\n",
    );
    for id in ["plant", "building", "line", "cell", "station"] {
        text += &format!("[[levels]]\nid='{id}'\n");
    }
    text += "[[roles]]\nid='job'\nlabel='Current job'\ndescription='Job running on this line'\n";
    for (i, id) in [
        "device", "address", "status", "plant", "building", "line", "cell", "station", "function",
    ]
    .iter()
    .enumerate()
    {
        text += &format!(
            "[[columns]]\nname='{id}'\nheader='{id}'\nsheet='Signals'\nposition={i}\norder={i}\nwidth=20\ndescription='Company field'\nkind='Text'\nallowed='None'\ngroup='What'\nexample=''\nalways_visible=true\nenabled_for=[]\nrequired_always=false\nrequired_for=[]\n"
        );
    }
    std::fs::write(dir.path().join("company.toml"), text).unwrap();
    let engine = Catalog::load(dir.path(), budget())
        .unwrap()
        .select(&selection("company"))
        .unwrap();
    contract(engine.clone());
    let mut a = row(&engine, "a");
    a.set_cell("station", "first".into());
    a.set_cell("function", "job".into());
    let mut b = a.clone();
    b.address = "b".into();
    b.set_cell("station", "second".into());
    let mappings =
        kyubi_context::context_mapping::check(&engine, &[channel("a")], &[a.clone()]).unwrap();
    assert_eq!(
        mappings[0].path.as_ref().unwrap().role.as_deref(),
        Some("job")
    );
    assert!(
        kyubi_context::context_mapping::check(
            &engine,
            &[channel("a"), channel("b")],
            &[a, b.clone()]
        )
        .is_err()
    );
    b.set_cell("line", "another".into());
    assert!(kyubi_context::context_mapping::check(&engine, &[channel("b")], &[b]).is_ok());
}
#[test]
fn catalog_rejects_duplicate_ids_cycles_unknown_parents_and_excessive_input() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.toml"), "id='a'\nextends=['b']").unwrap();
    std::fs::write(dir.path().join("b.toml"), "id='b'\nextends=['a']").unwrap();
    assert!(
        Catalog::load(dir.path(), budget())
            .unwrap()
            .select(&selection("a"))
            .is_err()
    );
    std::fs::write(dir.path().join("b.toml"), "id='a'").unwrap();
    assert!(Catalog::load(dir.path(), budget()).is_err());
    std::fs::remove_file(dir.path().join("b.toml")).unwrap();
    assert!(
        Catalog::load(dir.path(), budget())
            .unwrap()
            .select(&selection("a"))
            .is_err()
    );
    assert!(Catalog::load(dir.path(), NonZeroUsize::new(1).unwrap()).is_err());
}

#[test]
fn alignment_can_reference_inherited_levels_and_company_diffs_use_its_schema() {
    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::copy(
        root.join("context/schema/common.toml"),
        dir.path().join("common.toml"),
    )
    .unwrap();
    let company =
        std::fs::read_to_string(root.join("testdata/context-010/company-schema.toml")).unwrap();
    std::fs::write(dir.path().join("company.toml"), company).unwrap();
    std::fs::write(dir.path().join("derived.toml"),"id='derived'\nextends=['company']\n[aligns]\npack='company'\n[aligns.levels]\nstation='station'\n").unwrap();
    let engine = Catalog::load(dir.path(), budget())
        .unwrap()
        .select(&selection("derived"))
        .unwrap();
    let schema = engine.mapping_schema().unwrap();
    let a = row(&engine, "a");
    let mut b = a.clone();
    b.set_cell("station", "Another Station".into());
    let changes =
        kyubi_context::mapping_diff::diff_mappings(&schema, &[a], std::slice::from_ref(&b));
    assert_eq!(changes.changed.len(), 1);
    assert_eq!(changes.changed[0].fields[0].after, "another-station");
    assert!(schema.place(&b).ends_with("/another-station"));
    std::fs::write(dir.path().join("derived.toml"),"id='derived'\nextends=['company']\n[aligns]\npack='company'\n[aligns.levels]\nunknown='station'\n").unwrap();
    assert!(
        Catalog::load(dir.path(), budget())
            .unwrap()
            .select(&selection("derived"))
            .is_err()
    );
}

#[test]
fn empty_selection_does_not_interpret_undeclared_legacy_columns() {
    let engine = Engine::empty(budget());
    let mut row = row(&engine, "address");
    row.min = "opaque text".into();
    row.max = "another value".into();
    row.uom = "opaque units that exceed the typed measurement format".into();
    let result =
        kyubi_context::context_mapping::check(&engine, &[channel("address")], &[row]).unwrap();
    assert!(result[0].range.is_none() && result[0].uom.is_none());
}

#[test]
fn overlapping_aliases_do_not_rewrite_other_levels_or_roles() {
    use kyubi_core::context::ContextResolver;
    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::copy(
        root.join("context/schema/common.toml"),
        dir.path().join("common.toml"),
    )
    .unwrap();
    std::fs::write(dir.path().join("aliases.toml"),"id='aliases'\nextends=['common']\ntopic_template='{a}/{b}'\nowner_level='a'\nmember_template='{b}'\nrole_field='a'\n[[levels]]\nid='a'\nfield='b'\n[[levels]]\nid='b'\nfield='a'\n[[roles]]\nid='first'\nlabel='First role'\ndescription='Reads original source cell'\n").unwrap();
    let engine = Catalog::load(dir.path(), budget())
        .unwrap()
        .select(&selection("aliases"))
        .unwrap();
    let fields = std::collections::BTreeMap::from([
        ("a".into(), "first".into()),
        ("b".into(), "second".into()),
    ]);
    let resolved = engine.resolve(&fields, "raw").unwrap();
    assert_eq!(resolved.path.to_string(), "second/first");
    assert_eq!(resolved.topic, "second/first");
    assert_eq!(resolved.role.as_deref(), Some("first"));
    assert_eq!(fields["a"], "first");
}
