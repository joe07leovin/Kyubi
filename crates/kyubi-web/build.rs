//! Embed previously built static assets; end users need no JavaScript toolchain.
use std::{
    env, fs,
    path::{Path, PathBuf},
};
fn main() {
    let root = Path::new("../../web/dist");
    println!("cargo:rerun-if-changed=../../web/dist");
    let mut entries = Vec::new();
    if root.exists() {
        collect(root, root, &mut entries);
    }
    entries.sort();
    let mut code = String::from("pub(crate) static ASSETS: &[(&str, &[u8])] = &[\n");
    for (route, file) in entries {
        code.push_str(&format!("({route:?}, include_bytes!({file:?})),\n"));
    }
    code.push_str("];\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default()).join("assets.rs");
    fs::write(out, code).unwrap_or_else(|e| panic!("Cannot generate bundled assets: {e}"));
}
fn collect(root: &Path, folder: &Path, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(folder).unwrap_or_else(|e| panic!("Cannot read web build: {e}")) {
        let path = entry
            .unwrap_or_else(|e| panic!("Cannot read asset: {e}"))
            .path();
        if path.is_dir() {
            collect(root, &path, out);
        } else {
            let route = format!(
                "/{}",
                path.strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/")
            );
            let absolute =
                fs::canonicalize(&path).unwrap_or_else(|e| panic!("Cannot resolve asset: {e}"));
            out.push((route, absolute.to_string_lossy().into_owned()));
        }
    }
}
