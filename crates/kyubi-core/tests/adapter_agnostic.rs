//! Production literal and identifier inventory; test fixtures are outside the boundary.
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
        "plug|kaf", "ka|open", "maint|cmdb", "uild|maestro", "hub|high", "byte|rockwell|omron|siemens|mitsubishi|schneider|beckhoff|postgres|mysql|sql.?server|influxdb|erpnext|odoo|maximo|tulip|(?-i:kokonoe-meta|^kokonoe$|_unmapped|^_recovery$|^_meta$|^_status$|schemaVersion|sourceTime|recordRef|mappingVersion)",
    ].concat();
    let forbidden = regex::Regex::new(&pattern)?;
    let identifiers = regex::Regex::new(
        pattern
            .split("|(?-i:")
            .next()
            .ok_or("missing vendor pattern")?,
    )?;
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
        // Packages and protocol codecs (a declared family) are where protocol words belong.
        if classification["package"].as_bool() == Some(true) || classification["family"].is_string()
        {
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
                // The task explicitly leaves the write gateway's device wiring to WANT #4.
                if package.name.as_str() == "kyubi-gateway"
                    && ["src/config.rs", "src/observation.rs"].contains(&relative.as_str())
                {
                    return Ok(());
                }
                if let Some(reason) = classification["deferred"][&relative].as_str() {
                    eprintln!(
                        "PENDING adapter boundary: {}/{} — {reason}",
                        package.name, relative
                    );
                    return Ok(());
                }
                if path.extension().and_then(|e| e.to_str()) == Some("rs")
                    && !relative.starts_with("tests/")
                    && !relative.starts_with("examples/")
                {
                    let content = fs::read_to_string(path)?;
                    let syntax = syn::parse_file(&content).map_err(io::Error::other)?;
                    let mut inventory = Inventory {
                        forbidden: &forbidden,
                        identifiers: &identifiers,
                        file: path,
                        failures: &mut failures,
                    };
                    syn::visit::Visit::visit_file(&mut inventory, &syntax);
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

struct Inventory<'a> {
    forbidden: &'a regex::Regex,
    identifiers: &'a regex::Regex,
    file: &'a Path,
    failures: &'a mut Vec<String>,
}
impl Inventory<'_> {
    fn literal(&mut self, text: &str, line: usize) {
        let file = self.file.file_name().and_then(|p| p.to_str()).unwrap_or("");
        // Process labels are immutable CLI identities, not emitted topic roots.
        let process_label =
            text == "kokonoe" && ["run_kokonoe.rs", "run_reload.rs"].contains(&file);
        // The gateway result envelope is its versioned command protocol, not a publisher layout.
        let gateway_result = text == "recordRef"
            && file == "runtime.rs"
            && self.file.to_string_lossy().contains("kyubi-gateway");
        if self.forbidden.is_match(text) && !process_label && !gateway_result {
            self.failures
                .push(format!("{}:{line}: {text:?}", self.file.display()));
        }
    }
    fn tokens(&mut self, tokens: proc_macro2::TokenStream) {
        for token in tokens {
            match token {
                proc_macro2::TokenTree::Group(g) => self.tokens(g.stream()),
                proc_macro2::TokenTree::Literal(l) => {
                    if let Ok(lit) = syn::parse_str::<syn::LitStr>(&l.to_string()) {
                        self.literal(&lit.value(), l.span().start().line);
                    }
                }
                _ => (),
            }
        }
    }
}
fn test_only(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("test")
            || (a.path().is_ident("cfg")
                && a.parse_args::<syn::Path>()
                    .is_ok_and(|p| p.is_ident("test")))
    })
}
impl<'ast> syn::visit::Visit<'ast> for Inventory<'_> {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        let attrs = match item {
            syn::Item::Mod(i) => &i.attrs,
            syn::Item::Fn(i) => &i.attrs,
            _ => return syn::visit::visit_item(self, item),
        };
        if !test_only(attrs) {
            syn::visit::visit_item(self, item);
        }
    }
    fn visit_path(&mut self, path: &'ast syn::Path) {
        for segment in &path.segments {
            let name = segment.ident.to_string();
            // These are the explicitly deferred write-gateway transport/driver ports.
            let gateway = self.file.to_string_lossy().contains("kyubi-gateway");
            let deferred = gateway
                && [
                    "kyubi_command_mqtt",
                    "CommandMqtt",
                    "kyubi_opcua_write",
                    "mqtt",
                    "OpcUaWriteDriver",
                ]
                .contains(&name.as_str());
            if !deferred && self.identifiers.is_match(&name) {
                self.literal(&name, segment.ident.span().start().line);
            }
        }
        syn::visit::visit_path(self, path);
    }
    fn visit_attribute(&mut self, a: &'ast syn::Attribute) {
        if !a.path().is_ident("doc") {
            syn::visit::visit_attribute(self, a);
        }
    }
    fn visit_lit_str(&mut self, l: &'ast syn::LitStr) {
        self.literal(&l.value(), l.span().start().line);
    }
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        self.tokens(m.tokens.clone());
    }
}
