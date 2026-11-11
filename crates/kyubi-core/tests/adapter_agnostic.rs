//! Architectural boundary guard; scans itself as well as every other test.
use std::{fs, io, path::Path};

fn files(directory: &Path, visit: &mut impl FnMut(&Path) -> io::Result<()>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            files(&path, visit)?;
        } else {
            visit(&path)?;
        }
    }
    Ok(())
}

#[test]
fn shared_layers_have_no_adapter_knowledge() -> Result<(), Box<dyn std::error::Error>> {
    // Split spellings let this file participate in exactly the same scan.
    let pattern = [
        "(?i)opc", ".?", "ua|mod", "bus|plc", "4x|\\bs", "7\\b|we", "ft|mq", "tt|spark",
        "plug|kaf", "ka",
    ]
    .concat();
    let forbidden = regex::Regex::new(&pattern)?;
    for probe in [
        ["OPC", " UA"].concat(),
        ["mod", "bus"].concat(),
        ["plc", "4x"].concat(),
        ["s", "7"].concat(),
        ["we", "ft"].concat(),
    ] {
        assert!(forbidden.is_match(&probe));
    }
    for probe in ["ordinary-adapter", "s70", "as7"] {
        assert!(!forbidden.is_match(probe));
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("missing crates root")?;
    let mut failures = Vec::new();
    let metadata = cargo_metadata::MetadataCommand::new()
        .current_dir(root.parent().ok_or("missing workspace")?)
        .no_deps()
        .exec()?;
    for package in metadata.workspace_packages() {
        let classification = &package.metadata["kyubi"];
        if classification["package"].as_bool() == Some(true) {
            continue;
        }
        if let Some(reason) = classification["pending"].as_str() {
            eprintln!("PENDING adapter boundary: {} — {reason}", package.name);
            continue;
        }
        let directory = package
            .manifest_path
            .parent()
            .ok_or("missing package directory")?;
        files(directory.as_std_path(), &mut |path| {
            if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("rs" | "toml")
            ) {
                let relative = path
                    .strip_prefix(directory.as_std_path())
                    .map_err(io::Error::other)?
                    .to_string_lossy()
                    .replace('\\', "/");
                if let Some(reason) = classification["deferred"][&relative].as_str() {
                    eprintln!(
                        "PENDING adapter boundary: {}/{} — {reason}",
                        package.name, relative
                    );
                    return Ok(());
                }
                let content = fs::read_to_string(path)?;
                for (line, text) in content.lines().enumerate() {
                    if forbidden.is_match(text) {
                        failures.push(format!("{}:{}: {text}", path.display(), line + 1));
                    }
                }
            }
            Ok(())
        })?;
    }
    let old_name = ["we", "ft"].concat();
    files(root, &mut |path| {
        let bytes = fs::read(path)?;
        if String::from_utf8_lossy(&bytes)
            .to_lowercase()
            .contains(&old_name)
            || path.to_string_lossy().to_lowercase().contains(&old_name)
        {
            failures.push(format!("{}: retired publishing name", path.display()));
        }
        Ok(())
    })?;
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
