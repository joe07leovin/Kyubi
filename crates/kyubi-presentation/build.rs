//! Generate the default quality words from the owned asset (moved from kyubi-core's build),
//! and the gap causes' published names and screen words from the kinds table.
use std::{env, fs, path::PathBuf};

#[derive(serde::Deserialize)]
struct Kinds {
    gap_cause: Vec<GapCauseRow>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GapCauseRow {
    code: u8,
    name: String,
    word: String,
}

/// The gap-cause rows of `config/kinds.toml`, refused at build when they collide.
fn gap_causes() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../config/kinds.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let kinds: Kinds = toml::from_str(&fs::read_to_string(path)?)?;
    let mut codes = std::collections::BTreeSet::new();
    let mut names = std::collections::BTreeSet::new();
    for cause in &kinds.gap_cause {
        if cause.code == 0 || !codes.insert(cause.code) || !names.insert(cause.name.as_str()) {
            return Err(format!(
                "gap cause {} {:?} collides or is zero",
                cause.code, cause.name
            )
            .into());
        }
    }
    let rows: String = kinds
        .gap_cause
        .iter()
        .map(|c| format!("({}, {:?}, {:?}),", c.code, c.name, c.word))
        .collect();
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("gap_causes.rs"),
        format!(
            "/// Listed gap causes from `config/kinds.toml`: code, published name, screen word.
             pub const GAP_CAUSES: &[(u8, &str, &str)] = &[{rows}];
"
        ),
    )?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    gap_causes()?;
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
