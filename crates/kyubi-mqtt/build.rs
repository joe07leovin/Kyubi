//! Compile only the adapter-owned declared defaults; no runtime fallback literals.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let asset = "src/settings.toml";
    println!("cargo:rerun-if-changed={asset}");
    let declaration: toml::Table = toml::from_str(&std::fs::read_to_string(asset)?)?;
    let fields = declaration["adapter"]["fields"]
        .as_array()
        .ok_or("Missing MQTT fields")?;
    let mut defaults = String::new();
    for field in fields {
        let key = field["id"].as_str().ok_or("Missing MQTT field identity")?;
        let value = field["default"]
            .as_str()
            .ok_or("Missing MQTT field default")?;
        if field["kind"]["type"].as_str() == Some("boolean") {
            value.parse::<bool>()?;
        } else {
            let parsed = value.parse::<i64>()?;
            let min = field["kind"]["min"].as_integer().ok_or("Missing minimum")?;
            let max = field["kind"]["max"].as_integer().ok_or("Missing maximum")?;
            if !(min..=max).contains(&parsed) {
                return Err("MQTT default exceeds its declaration".into());
            }
        }
        defaults.push_str(&format!("{key}: {value},\n"));
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("mqtt_defaults.rs"),
        format!(
            "/// Compiled defaults from the owned declaration.\npub const DEFAULT_SETTINGS: MqttSettings = MqttSettings {{ {defaults} }};\n"
        ),
    )?;
    Ok(())
}
