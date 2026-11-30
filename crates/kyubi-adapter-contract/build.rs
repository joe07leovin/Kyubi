//! Generate the host's configuration defaults from the owned assets (moved from kyubi-core's
//! build with the configuration module).
use std::{env, fs, num::NonZeroU32, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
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
    let validity = host["security"]["validity_days"]
        .as_integer()
        .and_then(|value| u32::try_from(value).ok())
        .and_then(NonZeroU32::new)
        .ok_or("invalid certificate lifetime default")?;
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
        let fields = fields.as_table().ok_or("host group must be a table")?;
        if group == "storage" && !fields.contains_key("retention") {
            generated.push_str("retention:None,");
        }
        for (field, value) in fields {
            if group == "storage" && field == "retention" {
                let target = value
                    .as_table()
                    .filter(|t| t.len() == 1)
                    .ok_or("retention needs one days or gb target")?;
                let (unit, amount) = target.iter().next().ok_or("missing retention target")?;
                let variant = match unit.as_str() {
                    "days" => "Days",
                    "gb" => "Gb",
                    _ => return Err("unknown retention target".into()),
                };
                let amount = amount
                    .as_integer()
                    .filter(|n| *n > 0)
                    .ok_or("positive retention target required")?;
                generated.push_str(&format!("retention:Some(Retention::{variant}(std::num::NonZeroU64::new({amount}).expect(\"validated retention\"))),"));
                continue;
            }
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
    sample_sources()
}

/// The shipped sample sources, read here so a broken document fails the build and never reads as
/// no sources (`sample_reading::Sources::shipped`).
fn sample_sources() -> Result<(), Box<dyn std::error::Error>> {
    let asset = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?)
        .join("../../context/formats/sample-sources.toml");
    println!("cargo:rerun-if-changed={}", asset.display());
    let document: toml::Table = toml::from_str(&fs::read_to_string(asset)?)?;
    if document.len() != 1 {
        return Err("sample-sources.toml names only `adapters`".into());
    }
    let adapters = document
        .get("adapters")
        .and_then(toml::Value::as_array)
        .ok_or("sample-sources.toml names its `adapters` list")?
        .iter()
        .map(|a| a.as_str().ok_or("a sample source is a name"))
        .collect::<Result<Vec<_>, _>>()?;
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("sample_sources.rs"),
        format!("const SHIPPED_SAMPLE_SOURCES: &[&str] = &{adapters:?};\n"),
    )?;
    Ok(())
}
