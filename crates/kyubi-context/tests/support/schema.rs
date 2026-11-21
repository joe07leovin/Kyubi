//! Test-only fixtures load the shipped packs explicitly; production has no implicit schema.
#![allow(dead_code, clippy::unwrap_used)]
use kyubi_context::{
    mapping_schema::MappingSchema,
    schema_pack::{Catalog, Engine, Selection},
};
use std::{collections::BTreeMap, num::NonZeroUsize, path::Path};
pub fn engine(ids: &[&str]) -> Engine {
    Catalog::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema"),
        NonZeroUsize::new(1_048_576).unwrap(),
    )
    .unwrap()
    .select(&Selection {
        packs: ids.iter().map(|id| (*id).to_owned()).collect(),
        defaults: BTreeMap::from([("enterprise".into(), "gis".into())]),
        ..Selection::default()
    })
    .unwrap()
    .with_naming(naming())
}
pub fn schema() -> MappingSchema {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema/mapping-format.toml");
    let pack: kyubi_context::schema_pack::SchemaPack =
        toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let active = ["isa95", "isa88", "isa51"]
        .into_iter()
        .map(String::from)
        .collect();
    MappingSchema::from_columns(&pack.columns, &pack.roles, Some(&active))
        .unwrap()
        .bind(&pack)
        .with_defaults(&BTreeMap::from([("site".into(), "pbg".into())]))
        .with_naming(naming())
}
pub fn resolved(parts: [String; 6]) -> kyubi_context_contract::context::ResolvedContext {
    use kyubi_context_contract::context::ContextResolver;
    let fields = ["enterprise", "site", "area", "unit", "equipment", "signal"]
        .into_iter()
        .map(String::from)
        .zip(parts)
        .collect();
    engine(&["isa95"]).resolve(&fields, "test-address").unwrap()
}

pub fn naming() -> kyubi_context::naming_pack::Naming {
    kyubi_context::naming_pack::Naming::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/naming"),
        &["industrial".into()],
        NonZeroUsize::new(1_048_576).unwrap(),
    )
    .unwrap()
}
