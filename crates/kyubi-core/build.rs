//! Generate library defaults from the owned asset without runtime core I/O.
use serde::Deserialize;
use std::{
    env, fs,
    num::{NonZeroU32, NonZeroU64, NonZeroUsize},
    path::PathBuf,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Defaults {
    planning: Planner,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Planner {
    max_age_ms: NonZeroU64,
    skew_margin_ms: u64,
    chunk_span_ms: NonZeroU64,
    // Parse the host-only budget for schema validation; it is not a domain default.
    #[serde(rename = "max_chunks")]
    _max_chunks: NonZeroUsize,
}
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
    let asset = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?)
        .join("../../config/recovery-planner-defaults.toml");
    println!("cargo:rerun-if-changed={}", asset.display());
    let defaults: Defaults = toml::from_str(&fs::read_to_string(asset)?)?;
    let plan = defaults.planning;
    let planner = format!(
        "pub(crate) const MAX_AGE_MS:u64={};\npub(crate) const SKEW_MARGIN_MS:u64={};\npub(crate) const CHUNK_SPAN_MS:u64={};\n",
        plan.max_age_ms, plan.skew_margin_ms, plan.chunk_span_ms
    );
    let host_asset =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../config/host-defaults.toml");
    println!("cargo:rerun-if-changed={}", host_asset.display());
    let mut host: toml::Table = toml::from_str(&fs::read_to_string(host_asset)?)?;
    let runtime_asset =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../config/runtime-defaults.toml");
    println!("cargo:rerun-if-changed={}", runtime_asset.display());
    let runtime: toml::Table = toml::from_str(&fs::read_to_string(runtime_asset)?)?;
    for (key, value) in runtime {
        if host.insert(key, value).is_some() {
            return Err("duplicate owned default".into());
        }
    }
    let dedupe = host["collector"]["default_dedupe_skew_ms"]
        .as_integer()
        .filter(|v| *v >= 0)
        .ok_or("invalid dedupe default")?;
    let validity = host["security"]["validity_days"]
        .as_integer()
        .and_then(|value| u32::try_from(value).ok())
        .and_then(NonZeroU32::new)
        .ok_or("invalid certificate lifetime default")?;
    // The recovery planner owns its dedupe default; the host settings only carry the value.
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("planner_defaults.rs"),
        format!("{planner}pub(crate) const DEFAULT_DEDUPE_MS:u64={dedupe};\n"),
    )?;
    let mut generated = format!(
        "/// Compatibility default generated from the shared security settings asset.\npub const DEFAULT_CERTIFICATE_VALIDITY_DAYS:u32={validity};\n"
    );
    for field in ["page_records", "scan_records"] {
        let value = host["inspection"][field]
            .as_integer()
            .ok_or("invalid inspection default")?;
        generated.push_str(&format!(
            "pub(crate) const DEFAULT_INSPECTION_{}:usize={value};\n",
            field.to_uppercase()
        ));
    }
    for (group, fields) in host {
        let name = match group.as_str() {
            "ui" => "UiPolicy".to_owned(),
            "fault_controls" => "crate::fault_control::FaultControls".to_owned(),
            _ => format!("{}Policy", group[..1].to_uppercase() + &group[1..]),
        };
        generated.push_str(&format!(
            "impl Default for {name} {{ fn default()->Self {{ Self {{"
        ));
        for (field, value) in fields.as_table().ok_or("host group must be a table")? {
            let value = value
                .as_integer()
                .filter(|v| *v >= 0)
                .ok_or("non-negative host default required")?;
            if field == "default_dedupe_skew_ms"
                || (field.starts_with("workbook_")
                    && !["workbook_extra_width", "workbook_spare_rows"].contains(&field.as_str()))
            {
                generated.push_str(&format!("{field}:{value},"));
            } else {
                if value == 0 {
                    return Err("positive host default required".into());
                }
                generated.push_str(&format!("{field}:match std::num::NonZero::new({value}){{Some(v)=>v,None=>panic!(\"invalid bundled default\")}},"));
            }
        }
        generated.push_str("} } }\n");
    }
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("host_defaults.rs"),
        generated,
    )?;
    Ok(())
}
