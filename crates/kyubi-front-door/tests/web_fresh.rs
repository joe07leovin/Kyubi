//! The release check of build.rs: a web/dist older than its sources is stale, one missing is missing.
#![allow(clippy::unwrap_used)]
#[path = "../build/web_fresh.rs"]
mod web_fresh;

use std::{fs, thread, time::Duration};
use web_fresh::{Fresh, check};

fn web() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/main.tsx"), "one").unwrap();
    dir
}

fn build(dir: &std::path::Path) {
    fs::create_dir_all(dir.join("dist")).unwrap();
    fs::write(dir.join("dist/index.html"), "<html></html>").unwrap();
}

#[test]
fn no_build_is_missing() {
    assert_eq!(check(web().path()), Fresh::Missing);
}

#[test]
fn a_build_after_its_sources_is_current() {
    let dir = web();
    thread::sleep(Duration::from_millis(20));
    build(dir.path());
    assert_eq!(check(dir.path()), Fresh::Current);
}

#[test]
fn a_source_changed_after_the_build_makes_it_stale() {
    let dir = web();
    build(dir.path());
    thread::sleep(Duration::from_millis(20));
    fs::write(dir.path().join("src/main.tsx"), "two").unwrap();
    assert_eq!(
        check(dir.path()),
        Fresh::Stale(dir.path().join("src/main.tsx"))
    );
}

#[test]
fn installed_tools_are_not_sources() {
    let dir = web();
    build(dir.path());
    thread::sleep(Duration::from_millis(20));
    fs::create_dir_all(dir.path().join("src/node_modules")).unwrap();
    fs::write(dir.path().join("src/node_modules/x.js"), "x").unwrap();
    assert_eq!(check(dir.path()), Fresh::Current);
}
