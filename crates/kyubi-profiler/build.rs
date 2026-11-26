//! Compile the reviewed numeric limits for the maths settings and sealed verdict reader.
use std::{collections::BTreeMap, env, fmt::Write as _, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = "../../config/maths-fit-limits.toml";
    println!("cargo:rerun-if-changed={path}");
    let limits: BTreeMap<String, u32> = toml::from_str(&fs::read_to_string(path)?)?;
    let mut definitions = String::new();
    for (key, value) in limits {
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') || value == 0
        {
            return Err(format!("invalid maths fit limit {key}").into());
        }
        writeln!(
            definitions,
            "pub(super) const {}: usize = {value};",
            key.to_ascii_uppercase()
        )?;
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?).join("fit_limits.rs"),
        definitions,
    )?;
    Ok(())
}
