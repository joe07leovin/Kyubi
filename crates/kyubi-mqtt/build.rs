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
    let compatibility_asset = "src/settings-v1-compatibility.toml";
    println!("cargo:rerun-if-changed={compatibility_asset}");
    let compatibility: toml::Table =
        toml::from_str(&std::fs::read_to_string(compatibility_asset)?)?;
    let historical_batch = compatibility["view_rebuild_records"]
        .as_integer()
        .ok_or("Missing historical rebuild batch")?;
    let historical =
        format!("pub(crate) const LEGACY_VIEW_REBUILD_RECORDS: u64 = {historical_batch};\n");
    let payload_asset = "../../connectors/native-mqtt/payload.toml";
    println!("cargo:rerun-if-changed={payload_asset}");
    let payload: toml::Table = toml::from_str(&std::fs::read_to_string(payload_asset)?)?;
    let payload_depth = payload["json_depth"]
        .as_integer()
        .filter(|depth| *depth > 0)
        .ok_or("Invalid payload parser budget")?;
    let historical =
        format!("{historical}pub(crate) const PAYLOAD_JSON_DEPTH: usize = {payload_depth};\n");
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("mqtt_defaults.rs"),
        format!(
            "/// Compiled defaults from the owned declaration.\npub const DEFAULT_SETTINGS: MqttSettings = MqttSettings {{ {defaults} }};\n{historical}"
        ),
    )?;
    Ok(())
}
