//! Embed the shipped write profiles (context/formats/*.toml with an `id` and a `family`), so a
//! package carries every profile the release ships and a profile added there needs no code:
//! `writer::shipped_profile` finds it by id. A profile that does not read fails the build.
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../context/formats");
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut paths: Vec<PathBuf> = fs::read_dir(&folder)?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<_, _>>()?;
    paths.retain(|p| p.extension().is_some_and(|x| x == "toml"));
    paths.sort();
    let mut generated = String::from("const SHIPPED_PROFILES: &[(&str, &str)] = &[\n");
    for path in paths {
        println!("cargo:rerun-if-changed={}", path.display());
        let document: toml::Table = toml::from_str(&fs::read_to_string(&path)?)?;
        let (Some(id), true) = (
            document.get("id").and_then(toml::Value::as_str),
            document.contains_key("family"),
        ) else {
            continue;
        };
        generated.push_str(&format!(
            "    ({id:?}, include_str!({:?})),\n",
            path.display().to_string()
        ));
    }
    generated.push_str("];\n");
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("shipped_profiles.rs"),
        generated,
    )?;
    Ok(())
}
