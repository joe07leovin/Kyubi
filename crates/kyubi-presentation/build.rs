//! Generate the default quality words from the owned asset (moved from kyubi-core's build).
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let words_path =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../config/quality-words.toml");
    println!("cargo:rerun-if-changed={}", words_path.display());
    let words: std::collections::BTreeMap<String, String> =
        toml::from_str(&fs::read_to_string(words_path)?)?;
    let word_fields = words
        .iter()
        .map(|(key, value)| format!("{key}: {:?}.into()", value))
        .collect::<Vec<_>>()
        .join(",");
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("quality_words.rs"),
        "impl Default for QualityWords {fn default()->Self{Self{$FIELDS}}}"
            .replace("$FIELDS", &word_fields),
    )?;
    Ok(())
}
