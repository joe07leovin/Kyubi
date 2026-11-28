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
    let mappings = kyubi_context::context_mapping::check(
        &engine,
        std::slice::from_ref(&channel),
        std::slice::from_ref(&row),
    )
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
    let snapshot = kyubi_context::context_mapping::snapshot(
        &engine,
        std::slice::from_ref(&channel),
        std::slice::from_ref(&row),
        "approved".into(),
        1000,
    )
    .unwrap();
    assert_eq!(
        snapshot
            .things
            .iter()
            .filter(|t| t.entity == "point")
            .count(),
        usize::from(
            !resolved.path.components().is_empty()
                && resolved.owner.is_some()
                && engine.pack.projection.contains_key("point")
        )
    );
    assert!(
        snapshot
            .things
            .iter()
            .filter(|p| p.entity == "point")
            .all(|p| p.fields["measure"].is_none() && p.fields["sort"].is_none())
    );
    let mut unsure = row.clone();
    unsure.status = "suggested".into();
    assert!(
        kyubi_context::context_mapping::snapshot(
            &engine,
            &[channel],
            &[unsure],
            "approved".into(),
            1000
        )
        .unwrap()
        .things
        .is_empty()
    );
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
    let combined = catalog
        .select(&Selection {
            packs: vec!["isa95".into(), "isa51".into()],
            ..Selection::default()
        })
        .unwrap()
        .mapping_schema()
        .unwrap();
    assert_eq!(
        combined
            .review_columns()
            .iter()
            .map(|column| column.field.as_str())
            .collect::<Vec<_>>(),
        [
            "equipment",
            "signal",
            "area",
            "unit",
            "equipment_class",
            "site",
            "uom"
        ]
    );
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
    use kyubi_context_contract::context::ContextResolver;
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

#[test]
fn empty_selection_never_guesses_even_when_names_and_rules_match() {
    use kyubi_context::mapping_export::{Suggest, merge};
    use kyubi_context::mapping_ontology::Ontology;
    use kyubi_context::mapping_prefill::{Known, Prefill, RuleMeans, SiteRule, TagGuess};
    let schema = Engine::empty(budget()).mapping_schema().unwrap();
    let ontology = Ontology::new(vec![], vec![], vec![]);
    let known = Known::default();
    let rules = [SiteRule {
        contains: "pump".into(),
        means: RuleMeans::new("area", "area", "guessed-area".into()),
    }];
    let prefill = Prefill::new(&ontology, &rules, &known, &schema);
    let base = TagGuess::default().with_cells([("area", "already-guessed".into())]);
    assert_eq!(
        prefill.guess(
            &["Area 2", "U200", "Pump-201", "BatchId"],
            "Pump.BatchId",
            None,
            base
        ),
        TagGuess::default()
    );
    let variable = kyubi_adapter_contract::discovery::BrowseVariable {
        names: None,
        node: "raw/+/# exact address".into(),
        name: "Pump.BatchId".into(),
        display_name: "Pump batch".into(),
        path: vec![
            "Area 2".into(),
            "U200".into(),
            "Pump-201".into(),
            "BatchId".into(),
        ],
        parent_type: None,
        suggested: PayloadEncoding::Bytes,
    };
    let output = merge(
        vec![],
        "fixture",
        &[variable],
        &[],
        &Default::default(),
        &Suggest::new(&rules, &known, &ontology, true, &schema),
    );
    let row = &output.rows[0];
    assert!(row.extra.is_empty() && row.guessed.is_empty() && row.confidence == "Low");
    assert!(row.equipment.is_empty() && row.signal.is_empty());
    assert_eq!(schema.place(row), "raw/+/# exact address");
}

#[test]
fn a_required_cell_on_two_sheets_has_one_diagnostic() {
    let engine = catalog().select(&selection("isa95")).unwrap();
    let mut row = row(&engine, "fixture-address");
    row.status.clear();
    let errors = kyubi_context::context_mapping::check(&engine, &[channel(&row.address)], &[row])
        .unwrap_err();
    assert_eq!(errors.len(), 1);
    assert!(
        matches!(&errors[0].kind, kyubi_context::MappingProblemKind::Context { field, .. } if field == "status")
    );
}

#[test]
fn presentation_cannot_reference_missing_fields_or_overwrite_source_identity() {
    let base = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema/common.toml"),
    )
    .unwrap()
    .replace(r#"id = "common""#, r#"id = "unsafe""#)
    .replace("abstract = true", "abstract = false");
    for declaration in [
        "edit_fields=['missing']",
        "edit_fields=['device']",
        "shared_fields=['address']",
        "naming={equipment='address'}",
        "role_field='device'",
        "summary=[{header='Value', kind='unknown', width=12.0}]",
        "review_columns=[{field='missing',header='Value',width=12}]",
        "review_columns=[{field='device',header='',width=12}]",
        "review_columns=[{field='device',header='Source',width=0}]",
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("unsafe.toml"),
            format!("{declaration}\n{base}"),
        )
        .unwrap();
        assert!(
            Catalog::load(dir.path(), budget())
                .and_then(|catalog| catalog.select(&selection("unsafe")))
                .is_err(),
            "{declaration}"
        );
    }
}

/// ISA-95's enterprise and process unit are optional levels: a machine named straight under its
/// area (EXAMPLE values) resolves without them, and they are left out of the topic with their
/// separators; a required level still refuses.
#[test]
fn optional_levels_are_left_out_of_the_path_and_topic() {
    use kyubi_context_contract::context::ContextResolver as _;
    let engine = catalog().select(&selection("isa95")).unwrap();
    let mut fields = std::collections::BTreeMap::from([
        ("site".to_owned(), "Example Plant".to_owned()),
        ("area".to_owned(), "AREA3".to_owned()),
        ("equipment".to_owned(), "DEV1".to_owned()),
        ("signal".to_owned(), "frequency".to_owned()),
    ]);
    let resolved = engine.resolve(&fields, "raw").unwrap();
    assert!(!resolved.topic.contains("//") && !resolved.topic.starts_with('/'));
    assert_eq!(resolved.topic.matches('/').count(), 3, "{}", resolved.topic);
    fields.insert("unit".into(), "U200".into());
    let with_unit = engine.resolve(&fields, "raw").unwrap();
    assert_eq!(
        with_unit.topic.matches('/').count(),
        4,
        "{}",
        with_unit.topic
    );
    fields.remove("area");
    assert!(engine.resolve(&fields, "raw").is_err());
}

#[test]
fn the_signed_site_name_is_the_default_of_the_packs_site_field() {
    let named = catalog()
        .select(&Selection {
            packs: vec!["isa95".into()],
            defaults: [("site".into(), " Porto Plant ".into())].into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(named.site_name(), Some("Porto Plant"));
    // Not named (or named only with spaces), and no pack at all: no name, never the box id.
    assert_eq!(
        catalog().select(&selection("isa95")).unwrap().site_name(),
        None
    );
    let blank = catalog()
        .select(&Selection {
            packs: vec!["isa95".into()],
            defaults: [("site".into(), "  ".into())].into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(blank.site_name(), None);
    assert_eq!(Engine::empty(budget()).site_name(), None);
}

/// The cloud walk's rows as the approved mapping keeps them: placed in Site › Tags (area,
/// equipment and signal as proposed) and confirmed by a person. The proposal taken stays recorded
/// as `guessed` (for learning), and the mapping holds no other mark of the person's decision.
#[test]
fn a_tag_confirmed_where_kyubi_proposed_it_is_in_the_plant_model() {
    let engine = catalog().select(&selection("isa95")).unwrap();
    let channel = channel("Group/SiteA/PLC1/AREA3/DEV1/PV");
    let mut row = RawMappingRow {
        device: "d".into(),
        address: "Group/SiteA/PLC1/AREA3/DEV1/PV".into(),
        status: "confirmed".into(),
        guessed: "area=AREA3;equipment=DEV1;signal=pv;signal_property=voltage".into(),
        ..Default::default()
    };
    for (column, value) in [
        ("site", "Example Plant"),
        ("area", "AREA3"),
        ("equipment", "DEV1"),
        ("signal", "pv"),
        ("signal_property", "voltage"),
    ] {
        row.set_cell(column, value.into());
    }
    let build = |row: &RawMappingRow| {
        kyubi_context::context_mapping::snapshot(
            &engine,
            std::slice::from_ref(&channel),
            std::slice::from_ref(row),
            "v".into(),
            1000,
        )
        .unwrap()
    };
    let snapshot = build(&row);
    let rows = snapshot.rows();
    let point = rows.iter().find(|r| r.entity == "point");
    assert!(point.is_some(), "{rows:?}");
    assert!(
        rows.iter().filter(|r| r.entity == "asset").count() >= 2,
        "{rows:?}"
    );
    // The meaning Kyubi guessed and nobody changed stays unknown.
    assert_eq!(
        point.unwrap().fields.get("measure").cloned().flatten(),
        None
    );
    // Not confirmed: nothing.
    row.status = "suggested".into();
    assert!(build(&row).rows().is_empty());
}

#[test]
fn mapping_rows_keep_the_confirmed_measure_identifier() {
    use kyubi_context::engineering::{MEASURE, row_fields};
    let engine = catalog().select(&selection("isa95")).unwrap();
    let raw = row(&engine, "sensor");
    let mut mappings =
        kyubi_context::context_mapping::check(&engine, &[channel(&raw.address)], &[raw]).unwrap();
    let mapping = &mut mappings[0];
    mapping.measure = None;
    assert!(!row_fields(&engine, mapping).contains_key(MEASURE));
    mapping.measure = Some("fixture_measure".into());
    assert_eq!(row_fields(&engine, mapping)[MEASURE], "fixture_measure");
}

/// A machine the model holds without a tag is placed by the pack that places a mapping row:
/// under what the site was set up with (or what the plant's machines share), in the group, and
/// spelled so that a row naming the same place and machine resolves to the same path.
#[test]
fn a_declared_item_is_placed_by_the_pack_where_a_row_of_the_same_names_would_be() {
    use kyubi_context_contract::context::ContextResolver as _;
    use std::collections::BTreeMap;
    let engine = catalog()
        .select(&Selection {
            packs: vec!["isa95".into()],
            defaults: [("site".into(), "Example Plant".into())].into(),
            ..Default::default()
        })
        .unwrap();
    let place = engine
        .declared_place(&BTreeMap::new(), "filter-hall.dexpi.xml", "P-311")
        .unwrap();
    let owner = engine.pack.owner_level.clone().unwrap();
    assert_eq!(place.last().unwrap().id, owner);
    let fields = BTreeMap::from([
        ("area".to_owned(), "filter-hall.dexpi.xml".to_owned()),
        ("equipment".to_owned(), "P-311".to_owned()),
        ("signal".to_owned(), "speed".to_owned()),
    ]);
    let row = engine.resolve(&fields, "raw").unwrap();
    assert_eq!(&row.path.components()[..place.len()], place.as_slice());
    // What the site was set up with stands, whatever the mapped machines happen to share.
    let shared = BTreeMap::from([
        (place[0].id.clone(), "Other Works".to_owned()),
        (place[1].id.clone(), "Only Area".to_owned()),
    ]);
    assert_eq!(
        engine
            .declared_place(&shared, "filter-hall.dexpi.xml", "P-311")
            .unwrap(),
        place
    );
    // A site that was never named in set-up: its level takes what every mapped machine
    // shares, and no further down (one area in the plant is not where every drawing goes).
    let unnamed = catalog().select(&selection("isa95")).unwrap();
    let under = unnamed.declared_place(&shared, "group", "P-311").unwrap();
    assert_eq!(
        under.iter().map(|l| l.segment.as_str()).collect::<Vec<_>>(),
        ["other-works", "group", "p-311"]
    );
    // Nothing set up and nothing mapped: the levels that must be filled take the group's name.
    let place = unnamed
        .declared_place(&BTreeMap::new(), "group", "P-311")
        .unwrap();
    assert!(place.len() >= 3 && place[0].segment == place[1].segment);
    // Hostile names never reach the tree as written: the pack's own segment rule rewrites
    // them into its pattern or refuses them, as it does for a mapping row.
    let most = engine.pack.segment.as_ref().unwrap().max_bytes.get();
    for bad in [
        "a/b",
        "x\u{0}y",
        "../../etc",
        "'; DROP TABLE asset;--",
        &"n".repeat(100_000),
    ] {
        if let Ok(place) = engine.declared_place(&BTreeMap::new(), "group", bad) {
            let written = &place.last().unwrap().segment;
            assert!(
                written.len() <= most
                    && written
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "{written:.40}"
            );
        }
    }
    assert!(
        engine
            .declared_place(&BTreeMap::new(), "group", "")
            .is_err()
    );
    // No schema, no machine level: nothing is placed by guess.
    assert!(
        Engine::empty(budget())
            .declared_place(&BTreeMap::new(), "group", "P-311")
            .is_err()
    );
}
