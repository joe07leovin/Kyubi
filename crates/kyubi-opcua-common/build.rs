//! Compile one owned SDK policy and frozen compatibility seed for both adapters.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "native-sdk")]
    {
        compile_sdk()?;
        compile_write()?;
    }
    Ok(())
}
#[cfg(feature = "native-sdk")]
fn compile_sdk() -> Result<(), Box<dyn std::error::Error>> {
    let asset = "src/native-sdk-policy.toml";
    println!("cargo:rerun-if-changed={asset}");
    let declaration: toml::Table = toml::from_str(&std::fs::read_to_string(asset)?)?;
    let fields = declaration["adapter"]["fields"]
        .as_array()
        .ok_or("Missing SDK fields")?;
    let default = |id: &str| -> Result<&str, Box<dyn std::error::Error>> {
        Ok(fields
            .iter()
            .find(|field| field["id"].as_str() == Some(id))
            .ok_or("Missing SDK field")?["default"]
            .as_str()
            .ok_or("Missing SDK default")?)
    };
    let legacy_asset = "src/sdk-legacy-019.toml";
    println!("cargo:rerun-if-changed={legacy_asset}");
    let legacy: toml::Table = toml::from_str(&std::fs::read_to_string(legacy_asset)?)?;
    if legacy.get("version").and_then(toml::Value::as_integer) != Some(1) {
        return Err("Invalid frozen SDK policy version".into());
    }
    let mut current_sdk = String::new();
    let mut legacy_sdk = String::new();
    let mut sdk_count = 0;
    for field in fields.iter().filter(|field| {
        field["id"]
            .as_str()
            .is_some_and(|id| id.starts_with("sdk_"))
    }) {
        let id = field["id"].as_str().ok_or("Missing SDK field identity")?;
        let key = id
            .strip_prefix("sdk_")
            .ok_or("Invalid SDK field identity")?;
        let current: u64 = default(id)?.parse()?;
        let previous = legacy
            .get(key)
            .and_then(toml::Value::as_integer)
            .ok_or("Missing frozen SDK value")?;
        let previous = u64::try_from(previous)?;
        for value in [current, previous] {
            let min = field["kind"]["min"]
                .as_integer()
                .ok_or("Missing SDK minimum")? as u64;
            let max = field["kind"]["max"]
                .as_integer()
                .ok_or("Missing SDK maximum")? as u64;
            if !(min..=max).contains(&value) {
                return Err("SDK default exceeds its declaration".into());
            }
        }
        current_sdk.push_str(&format!("{key}:{current},\n"));
        legacy_sdk.push_str(&format!("{key}:{previous},\n"));
        sdk_count += 1;
    }
    if sdk_count == 0 || legacy.len() != sdk_count + 1 {
        return Err("SDK compatibility fields differ from the declaration".into());
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("sdk_defaults.rs"),
        format!(
            "const DEFAULT_SDK_LIMITS:SdkLimits=SdkLimits{{version:SDK_POLICY_VERSION,{current_sdk}}};\nconst LEGACY_SDK_LIMITS:SdkLimits=SdkLimits{{version:1,{legacy_sdk}}};\n"
        ),
    )?;
    Ok(())
}

#[cfg(feature = "native-sdk")]
fn compile_write() -> Result<(), Box<dyn std::error::Error>> {
    let asset = "src/write-settings.toml";
    let legacy_asset = "src/write-legacy-019.toml";
    println!("cargo:rerun-if-changed={asset}");
    println!("cargo:rerun-if-changed={legacy_asset}");
    let declaration: toml::Table = toml::from_str(&std::fs::read_to_string(asset)?)?;
    let field = declaration["adapter"]["fields"]
        .as_array()
        .ok_or("Missing driver settings")?
        .iter()
        .find(|field| field["id"].as_str() == Some("disconnect_timeout_ms"))
        .ok_or("Missing driver disconnect setting")?;
    let current: u64 = field["default"]
        .as_str()
        .ok_or("Missing disconnect default")?
        .parse()?;
    let legacy: toml::Table = toml::from_str(&std::fs::read_to_string(legacy_asset)?)?;
    let previous = u64::try_from(
        legacy["disconnect_timeout_ms"]
            .as_integer()
            .ok_or("Missing compatibility deadline")?,
    )?;
    let min = u64::try_from(
        field["kind"]["min"]
            .as_integer()
            .ok_or("Missing deadline minimum")?,
    )?;
    let max = u64::try_from(
        field["kind"]["max"]
            .as_integer()
            .ok_or("Missing deadline maximum")?,
    )?;
    if !(min..=max).contains(&current) || !(min..=max).contains(&previous) {
        return Err("Disconnect policy exceeds its declaration".into());
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("write_defaults.rs"),
        format!(
            "const DEFAULT_DISCONNECT_MS:u64={current};\nconst LEGACY_DISCONNECT_MS:u64={previous};\n"
        ),
    )?;
    Ok(())
}
