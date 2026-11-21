//! Generate the recovery planner's defaults from the owned settings assets.
use serde::Deserialize;
use std::{
    env, fs,
    num::{NonZeroU64, NonZeroUsize},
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
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../config");
    let asset = root.join("recovery-planner-defaults.toml");
    println!("cargo:rerun-if-changed={}", asset.display());
    let plan = toml::from_str::<Defaults>(&fs::read_to_string(asset)?)?.planning;
    // The recovery planner owns its dedupe default; the host settings only carry the value.
    let host_asset = root.join("host-defaults.toml");
    println!("cargo:rerun-if-changed={}", host_asset.display());
    let host: toml::Table = toml::from_str(&fs::read_to_string(host_asset)?)?;
    let dedupe = host["collector"]["default_dedupe_skew_ms"]
        .as_integer()
        .filter(|v| *v >= 0)
        .ok_or("invalid dedupe default")?;
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("planner_defaults.rs"),
        format!(
            "pub(crate) const MAX_AGE_MS:u64={};\npub(crate) const SKEW_MARGIN_MS:u64={};\npub(crate) const CHUNK_SPAN_MS:u64={};\npub(crate) const DEFAULT_DEDUPE_MS:u64={dedupe};\n",
            plan.max_age_ms, plan.skew_margin_ms, plan.chunk_span_ms
        ),
    )?;
    Ok(())
}
