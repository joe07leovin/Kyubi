//! Profile folders this generic package is given: every `connectors/*`
//! folder holding `profile-*.json` or `suite-*.json` files that name
//! `"package": "native-odata"`. Adding a profile folder needs no code here.
#![allow(dead_code)]
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Repository root (the connectors folder lives there).
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
/// Parse one JSON file.
pub fn json(path: &Path) -> Result<Value, String> {
    serde_json::from_slice(&std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| format!("{}: {e}", path.display()))
}
/// `(folder, file name)` for every file `prefix*.json` of this package.
fn files(prefix: &str) -> Result<Vec<(PathBuf, String)>, String> {
    let mut out = Vec::new();
    let mut folders: Vec<PathBuf> = std::fs::read_dir(root().join("connectors"))
        .map_err(|e| e.to_string())?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    for folder in folders {
        let mut names: Vec<String> = std::fs::read_dir(&folder)
            .map_err(|e| e.to_string())?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| name.starts_with(prefix) && name.ends_with(".json"))
            .collect();
        names.sort();
        for name in names {
            if json(&folder.join(&name))?["package"] == "native-odata" {
                out.push((folder.clone(), name));
            }
        }
    }
    Ok(out)
}
/// Every profile settings file of this package.
pub fn profiles() -> Result<Vec<(PathBuf, String)>, String> {
    files("profile-")
}
/// Every shared-suite data file of this package.
pub fn suites() -> Result<Vec<(PathBuf, String)>, String> {
    files("suite-")
}
/// A profile's settings with its mapping read from its folder, as `--collect` does.
pub fn load(folder: &Path, profile: &str, endpoint: Option<&str>) -> Result<Value, String> {
    let limits = native_odata::policy()?;
    let mut settings = json(&folder.join(profile))?;
    native_odata::attach_mapping(&mut settings, folder, limits.mapping.document_bytes.get())?;
    if let Some(endpoint) = endpoint {
        settings["endpoint"] = endpoint.into();
    }
    Ok(settings)
}
