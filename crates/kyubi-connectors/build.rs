//! Compile adapter-owned defaults without runtime metadata parsing or file I/O.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let asset = "src/opcua/setup.toml";
    println!("cargo:rerun-if-changed={asset}");
    let declaration: toml::Table = toml::from_str(&std::fs::read_to_string(asset)?)?;
    let fields = declaration["adapter"]["fields"]
        .as_array()
        .ok_or("missing fields")?;
    let default = |id: &str| -> Result<&str, Box<dyn std::error::Error>> {
        let field = fields
            .iter()
            .find(|field| field["id"].as_str() == Some(id))
            .ok_or("missing browse declaration")?;
        Ok(field["default"].as_str().ok_or("missing browse default")?)
    };
    let root = default("browse_root")?;
    let depth: std::num::NonZeroU32 = default("browse_max_depth")?.parse()?;
    let nodes: std::num::NonZeroU32 = default("browse_max_nodes")?.parse()?;
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("browse_defaults.rs"),
        format!(
            "pub(super) const ROOT:&str={root:?};\npub(super) const DEPTH:u32={depth};\npub(super) const NODES:u32={nodes};\n"
        ),
    )?;
    Ok(())
}
