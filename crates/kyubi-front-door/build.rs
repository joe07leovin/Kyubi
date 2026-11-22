//! Embed the built web app (web/dist) so the binary serves it with no file or network access.
//! A build without web/dist embeds nothing; the door then says how to build the app.
use std::{env, fmt::Write as _, fs, path::Path};

fn kind(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        _ => "application/octet-stream",
    }
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) -> std::io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(fs::DirEntry::path);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            walk(root, &path, out)?;
        } else if let Ok(relative) = path.strip_prefix(root) {
            let web = relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push((format!("/{web}"), path.display().to_string()));
        }
    }
    Ok(())
}

fn main() -> std::io::Result<()> {
    let manifest = env::var("CARGO_MANIFEST_DIR").map_err(std::io::Error::other)?;
    let dist = Path::new(&manifest).join("../../web/dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    let mut files = Vec::new();
    if dist.is_dir() {
        let dist = dist.canonicalize()?;
        walk(&dist, &dist, &mut files)?;
        for (_, path) in &files {
            println!("cargo:rerun-if-changed={path}");
        }
        // A web/dist built before the fonts were bundled still serves, in a system face: say so.
        if !files.iter().any(|(web, _)| web.ends_with(".ttf")) {
            println!(
                "cargo:warning=web/dist has no font files; rebuild it with `npm --prefix web ci && npm --prefix web run build`"
            );
        }
    }
    let mut code = String::from("pub(crate) static FILES: &[(&str, &str, &[u8])] = &[\n");
    for (web, path) in &files {
        writeln!(
            code,
            "    ({web:?}, {:?}, include_bytes!({path:?})),",
            kind(Path::new(path))
        )
        .map_err(std::io::Error::other)?;
    }
    code.push_str("];\n");
    let out = env::var("OUT_DIR").map_err(std::io::Error::other)?;
    fs::write(Path::new(&out).join("web_assets.rs"), code)
}
