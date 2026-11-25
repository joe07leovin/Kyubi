//! Whether the built web app (web/dist) is older than the web sources it was built from.
//! Used by build.rs (a release refuses a stale or missing build) and tested in tests/web_fresh.rs.
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// What the sources are, beside web/: the app's own code and the files that decide its build.
pub const SOURCES: [&str; 7] = [
    "src",
    "visualisers",
    "index.html",
    "package.json",
    "package-lock.json",
    "vite.config.ts",
    "tsconfig.json",
];

/// The state of web/dist against web/.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fresh {
    /// web/dist/index.html exists and is not older than any source.
    Current,
    /// No web/dist/index.html.
    Missing,
    /// A source is newer than web/dist/index.html: the first such file found.
    Stale(PathBuf),
}

fn newest(path: &Path, best: &mut Option<(SystemTime, PathBuf)>) {
    let Ok(meta) = fs::metadata(path) else { return };
    if meta.is_dir() {
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            if entry.file_name() != "node_modules" {
                newest(&entry.path(), best);
            }
        }
    } else if let Ok(modified) = meta.modified()
        && best.as_ref().is_none_or(|(time, _)| modified > *time)
    {
        *best = Some((modified, path.to_owned()));
    }
}

/// The newest source file under `web` and its time.
pub fn newest_source(web: &Path) -> Option<(SystemTime, PathBuf)> {
    let mut best = None;
    for source in SOURCES {
        newest(&web.join(source), &mut best);
    }
    best
}

/// web/dist against the sources in `web`.
pub fn check(web: &Path) -> Fresh {
    let Ok(built) = fs::metadata(web.join("dist/index.html")).and_then(|m| m.modified()) else {
        return Fresh::Missing;
    };
    match newest_source(web) {
        Some((time, path)) if time > built => Fresh::Stale(path),
        _ => Fresh::Current,
    }
}
