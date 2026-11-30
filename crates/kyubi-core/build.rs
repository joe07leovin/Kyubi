//! Generate library defaults from the owned asset without runtime core I/O.
use serde::Deserialize;
use std::{env, fs, num::NonZeroUsize, path::PathBuf};

#[path = "src/kinds/table.rs"]
mod table;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kinds {
    frame: Frame,
    kind: Vec<KindRow>,
    gap_cause: Vec<GapCauseRow>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GapCauseRow {
    code: u8,
    name: String,
    word: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    site: u8,
    named: u8,
    named_max_bytes: NonZeroUsize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KindRow {
    code: u8,
    name: String,
    owner: String,
    /// The logs a record of this kind may be sealed in; empty means any log.
    #[serde(default)]
    logs: Vec<String>,
}

/// The kinds table is data: refused at build when it collides, then compiled in as constants.
fn kinds() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../config/kinds.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let kinds: Kinds = toml::from_str(&fs::read_to_string(path)?)?;
    let rows: Vec<_> = kinds
        .kind
        .iter()
        .map(|k| table::Row {
            code: k.code,
            name: &k.name,
            owner: &k.owner,
        })
        .collect();
    table::check(&rows, [kinds.frame.site, kinds.frame.named])?;
    let rows: String = rows
        .iter()
        .zip(&kinds.kind)
        .map(|(r, k)| format!("({}, {:?}, {:?}, &{:?}),", r.code, r.name, r.owner, k.logs))
        .collect();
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
    let causes: String = kinds
        .gap_cause
        .iter()
        .map(|c| format!("({}, {:?}, {:?}),", c.code, c.name, c.word))
        .collect();
    let frame = kinds.frame;
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("kinds_table.rs"),
        format!(
            "/// Listed kinds from `config/kinds.toml`: code, name, owner, the logs it may be sealed in.\n\
             pub const TABLE: &[(u8, &str, &str, &[&str])] = &[{rows}];\n\
             /// Listed gap causes from `config/kinds.toml`: code, published name, screen word.\n\
             pub const GAP_CAUSES: &[(u8, &str, &str)] = &[{causes}];\n\
             /// Frame code of the site header.\npub const SITE: u8 = {};\n\
             /// Frame code of a named kind.\npub const NAMED: u8 = {};\n\
             /// Longest named-kind name, in bytes.\npub const NAMED_MAX_BYTES: usize = {};\n",
            frame.site, frame.named, frame.named_max_bytes
        ),
    )?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    kinds()?;
    Ok(())
}
