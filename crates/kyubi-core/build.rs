//! Generate library defaults from the owned asset without runtime core I/O.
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
    let asset = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?)
        .join("../../config/recovery-planner-defaults.toml");
    println!("cargo:rerun-if-changed={}", asset.display());
    let defaults: Defaults = toml::from_str(&fs::read_to_string(asset)?)?;
    let plan = defaults.planning;
    let generated = format!(
        "pub(crate) const MAX_AGE_MS:u64={};\npub(crate) const SKEW_MARGIN_MS:u64={};\npub(crate) const CHUNK_SPAN_MS:u64={};\n",
        plan.max_age_ms, plan.skew_margin_ms, plan.chunk_span_ms
    );
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("planner_defaults.rs"),
        generated,
    )?;
    Ok(())
}
