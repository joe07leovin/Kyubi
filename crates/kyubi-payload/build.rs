//! The payload parser budget comes from this crate's own data (`payload.toml`, `json_depth`).
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let asset = "payload.toml";
    println!("cargo:rerun-if-changed={asset}");
    let payload: toml::Table = toml::from_str(&std::fs::read_to_string(asset)?)?;
    let depth = payload["json_depth"]
        .as_integer()
        .filter(|depth| *depth > 0)
        .ok_or("Invalid payload parser budget")?;
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("payload_depth.rs"),
        format!("/// Compiled from {asset}.\npub const PAYLOAD_JSON_DEPTH: usize = {depth};\n"),
    )?;
    Ok(())
}
