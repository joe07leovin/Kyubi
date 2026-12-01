//! One contract for shipped, company and absent naming selections.
#![allow(clippy::unwrap_used)]
use crate::schema_fixture as fixture;
use kyubi_adapter_contract::discovery::{BrowseVariable, EngineeringProperties};
use kyubi_context::{
    mapping_export::{Suggest, merge},
    mapping_ontology::{Ontology, Term, Unit},
    mapping_prefill::Known,
    naming_pack::Naming,
};
use kyubi_core::{EngineeringRange, PayloadEncoding, UnitOfMeasure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    num::NonZeroUsize,
    path::Path,
};
fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../")
}
fn ontology() -> Ontology {
    let v: Value =
        serde_json::from_slice(&std::fs::read(root().join("ontology/ont-001.json")).unwrap())
            .unwrap();
    let terms = |key: &str| {
        v[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| {
                let mut term = Term::new(x["name"].as_str().unwrap());
                term.synonyms = x["synonyms"]
                    .as_array()
                    .map(|xs| xs.iter().map(|s| s.as_str().unwrap().to_owned()).collect())
                    .unwrap_or_default();
                term.parent = x["parent"].as_str().map(str::to_owned);
                term.isa_letter = x["isa_letter"].as_str().and_then(|s| s.chars().next());
                term
            })
            .collect()
    };
    let units = v["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| Unit {
            code: x["code"].as_str().unwrap().into(),
            display: x["display"].as_str().unwrap().into(),
            measures: x["measures"].as_str().map(str::to_owned),
        })
        .collect();
    Ontology::new(
        terms("equipment_classes"),
        terms("signal_properties"),
        units,
    )
}
fn inputs() -> (Vec<BrowseVariable>, HashMap<String, EngineeringProperties>) {
    let cases: Vec<Value> = serde_json::from_slice(include_bytes!(
        "../../../../testdata/context-011/input.json"
    ))
    .unwrap();
    let mut properties = HashMap::new();
    let variables = cases
        .into_iter()
        .map(|v| {
            let node = v["address"].as_str().unwrap().to_owned();
            if !v["unit"].is_null() || !v["range"].is_null() {
                properties.insert(
                    node.clone(),
                    EngineeringProperties {
                        unit: v["unit"].as_str().map(|u| UnitOfMeasure::new(u).unwrap()),
                        range: v["range"].as_array().map(|r| {
                            EngineeringRange::new(r[0].as_f64().unwrap(), r[1].as_f64().unwrap())
                                .unwrap()
                        }),
                    },
                );
            }
            BrowseVariable {
                names: None,
                node,
                name: v["name"].as_str().unwrap().into(),
                display_name: v["display_name"].as_str().unwrap().into(),
                path: v["path"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| s.as_str().unwrap().into())
                    .collect(),
                parent_type: v["parent_type"].as_str().map(str::to_owned),
                suggested: PayloadEncoding::Bytes,
            }
        })
        .collect();
    (variables, properties)
}
#[test]
fn shipped_pack_preserves_all_captured_cells_confidence_and_reasons_byte_for_byte() {
    let (variables, properties) = inputs();
    let schema = fixture::schema();
    let ontology = ontology();
    let known = Known::default();
    let rows = merge(
        vec![],
        "demo-plant",
        &variables,
        &[],
        &properties,
        &Suggest::new(&[], &known, &ontology, true, &schema),
    )
    .rows;
    let values: Vec<Value> = rows
        .iter()
        .map(|row| {
            let cells: BTreeMap<_, _> = schema
                .flat_columns()
                .iter()
                // The historical golden deliberately captures only pre-existing columns.
                // Every one remains byte-identical; independent dictionary tests cover sort.
                .filter(|column| column.name != "signal_sort")
                .map(|column| (column.name.clone(), row.cell(&column.name).to_owned()))
                .collect();
            json!({"address":row.address,"cells":cells})
        })
        .collect();
    let actual = serde_json::to_string_pretty(&values).unwrap() + "\n";
    assert_eq!(
        actual.as_bytes(),
        include_bytes!("../../../../testdata/context-011/golden.json")
    );
}
#[test]
fn no_naming_pack_proposes_nothing_even_for_recognizable_names() {
    let (variables, properties) = inputs();
    let schema = fixture::schema().with_naming(Naming::default());
    let ontology = ontology();
    let known = Known::default();
    let rows = merge(
        vec![],
        "demo-plant",
        &variables,
        &[],
        &properties,
        &Suggest::new(&[], &known, &ontology, true, &schema),
    )
    .rows;
    assert_eq!(rows.len(), 34);
    for row in rows {
        assert!(
            row.guessed.is_empty()
                && row.equipment.is_empty()
                && row.signal.is_empty()
                && row
                    .cells
                    .iter()
                    .all(|(name, value)| schema.defaults().get(name) == Some(value))
        );
        assert_eq!(row.status, "suggested");
        assert_eq!(row.confidence, "Low");
        assert_eq!(row.confidence_reason, "Naming is not configured.");
    }
}
#[test]
fn a_company_pack_changes_any_declared_field_with_zero_engine_changes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("company.toml"),"id='company'\n[[fields]]\nname='company_purpose'\ntransliteration={'Ä'='custom'}\nrule_kind='Company purpose'\nrecord=true\n[[words]]\nfield='company_purpose'\nwords=['kessel']\nvalue='company-vessel'\n").unwrap();
    let naming = Naming::load(
        dir.path(),
        &["company".into()],
        NonZeroUsize::new(65536).unwrap(),
    )
    .unwrap();
    let schema = fixture::schema()
        .with_column(kyubi_context::mapping_schema::Column::text(
            "company_purpose",
            kyubi_context::mapping_schema::Sheet::Signals,
            100,
            24,
            "Company meaning",
        ))
        .with_naming(naming);
    let ontology = ontology();
    let known = Known::default();
    let variable = BrowseVariable {
        names: None,
        node: "raw-address".into(),
        name: "Kessel".into(),
        display_name: "Kessel".into(),
        path: vec!["Kessel".into()],
        parent_type: None,
        suggested: PayloadEncoding::Bytes,
    };
    let row = merge(
        vec![],
        "company",
        &[variable],
        &[],
        &HashMap::new(),
        &Suggest::new(&[], &known, &ontology, true, &schema),
    )
    .rows
    .remove(0);
    assert_eq!(row.cell("company_purpose"), "company-vessel");
    assert_eq!(row.confidence, "Low");
    assert!(row.is_guess("company_purpose"));
    assert!(row.equipment.is_empty());
    let rule = kyubi_context::mapping_prefill::RuleMeans::from_kind(
        "Company purpose",
        "new-value",
        &schema,
    )
    .unwrap();
    assert_eq!(rule.field, "company_purpose");
    assert_eq!(
        schema
            .namer()
            .normalize_field("company_purpose", "Ä", 64)
            .as_deref(),
        Some("custom")
    );
    assert_eq!(schema.namer().normalize("Ä", 64), None);
    assert_eq!(
        kyubi_context::mapping_prefill::rule_kinds(&schema),
        ["Company purpose"]
    );
}
#[test]
fn invalid_unknown_duplicate_and_excessive_naming_selections_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let limit = NonZeroUsize::new(65536).unwrap();
    std::fs::write(
        dir.path().join("one.toml"),
        "id='one'\n[[fields]]\nname='signal'\npatterns=['[']\n",
    )
    .unwrap();
    assert!(Naming::load(dir.path(), &["one".into()], limit).is_err());
    assert!(Naming::load(dir.path(), &["unknown".into()], limit).is_err());
    std::fs::write(
        dir.path().join("one.toml"),
        "id='one'\n[[fields]]\nname='unsafe;key'\n",
    )
    .unwrap();
    assert!(Naming::load(dir.path(), &["one".into()], limit).is_err());
    assert!(Naming::load(dir.path(), &[], NonZeroUsize::new(1).unwrap()).is_err());
    std::fs::write(dir.path().join("two.toml"), "id='one'\n").unwrap();
    assert!(Naming::load(dir.path(), &[], limit).is_err());
}

#[test]
fn company_overrides_shipped_word_rules_without_engine_edits_and_duplicate_selections_fail() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        root().join("context/naming/industrial.toml"),
        dir.path().join("seed.toml"),
    )
    .unwrap();
    std::fs::write(dir.path().join("company.toml"),"id='company'\n[[fields]]\nname='batch_role'\nrecord=true\n[[fields]]\nname='instrument_tag'\nfunction_letters='J'\nrecord=true\n[[words]]\nfield='batch_role'\nwords=['batch']\nvalue='recipe'\n").unwrap();
    let ids = vec!["industrial".into(), "company".into()];
    let limit = NonZeroUsize::new(1_048_576).unwrap();
    let schema = fixture::schema().with_naming(Naming::load(dir.path(), &ids, limit).unwrap());
    let ontology = ontology();
    let known = Known::default();
    let guess = kyubi_context::mapping_prefill::Prefill::new(&ontology, &[], &known, &schema)
        .guess(&["BatchId"], "BatchId", None, Default::default());
    assert_eq!(guess.cell("batch_role"), "recipe");
    let coded = kyubi_context::mapping_prefill::Prefill::new(&ontology, &[], &known, &schema)
        .guess(&["LJ201"], "LJ201", None, Default::default());
    assert_eq!(coded.cell("instrument_tag"), "LJ201");
    assert!(
        Naming::load(
            dir.path(),
            &["industrial".into(), "industrial".into()],
            limit
        )
        .is_err()
    );
}
