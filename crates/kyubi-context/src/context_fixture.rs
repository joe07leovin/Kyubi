//! Explicit schema selection for existing mapping workflow fixtures.
#![allow(clippy::unwrap_used)]
/// Add the chosen context, naming and dictionary packs to a test configuration.
pub fn with_schema(text: &str, packs: &[&str], defaults: &[(&str, &str)]) -> String {
    let mut document: toml::Value = toml::from_str(text).unwrap();
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema");
    let context = toml::Table::from_iter([
        (
            "directory".into(),
            toml::Value::String(directory.to_str().unwrap().into()),
        ),
        (
            "packs".into(),
            toml::Value::Array(
                packs
                    .iter()
                    .map(|s| toml::Value::String((*s).into()))
                    .collect(),
            ),
        ),
        (
            "defaults".into(),
            toml::Value::Table(
                defaults
                    .iter()
                    .map(|(k, v)| ((*k).into(), toml::Value::String((*v).into())))
                    .collect(),
            ),
        ),
    ]);
    document
        .as_table_mut()
        .unwrap()
        .insert("context".into(), toml::Value::Table(context));
    document.as_table_mut().unwrap().insert(
        "naming".into(),
        toml::Value::Table(toml::Table::from_iter([
            (
                "directory".into(),
                toml::Value::String(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../context/naming")
                        .to_str()
                        .unwrap()
                        .into(),
                ),
            ),
            (
                "packs".into(),
                toml::Value::Array(vec![toml::Value::String("industrial".into())]),
            ),
        ])),
    );
    document.as_table_mut().unwrap().insert(
        "dictionary".into(),
        toml::Value::Table(toml::Table::from_iter([
            (
                "directory".into(),
                toml::Value::String(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../context/dictionary")
                        .to_str()
                        .unwrap()
                        .into(),
                ),
            ),
            ("packs".into(), toml::Value::Array(vec!["ONT-001".into()])),
        ])),
    );
    toml::to_string(&document).unwrap()
}
