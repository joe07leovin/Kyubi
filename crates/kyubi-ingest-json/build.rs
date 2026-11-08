//! Compile adapter defaults from the same declaration rendered by the common editor.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let asset = "src/server-settings.json";
    println!("cargo:rerun-if-changed={asset}");
    let declaration: serde_json::Value = serde_json::from_slice(&std::fs::read(asset)?)?;
    let fields = declaration["adapter"]["fields"]
        .as_array()
        .ok_or("Missing ingress fields")?;
    let mut defaults = String::new();
    for field in fields {
        let key = field["id"]
            .as_str()
            .ok_or("Missing ingress field identity")?;
        let value = field["default"]
            .as_str()
            .ok_or("Missing ingress default")?
            .parse::<u64>()?;
        let min = field["kind"]["min"]
            .as_u64()
            .ok_or("Missing ingress minimum")?;
        let max = field["kind"]["max"]
            .as_u64()
            .ok_or("Missing ingress maximum")?;
        if !(min..=max).contains(&value) {
            return Err("Ingress default exceeds its declaration".into());
        }
        defaults.push_str(&format!("{key}:{value},"));
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("ingress_defaults.rs"),
        format!(
            "/// Compiled non-secret defaults from the owned ingress declaration.\npub const DEFAULT_INGRESS_SETTINGS: JsonIngressSettings = JsonIngressSettings {{ {defaults} }};\n"
        ),
    )?;
    Ok(())
}
