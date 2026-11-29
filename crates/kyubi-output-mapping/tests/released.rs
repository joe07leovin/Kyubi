//! Every released edge schema version is immutable: its canonical fingerprint is recorded in
//! `crates/kyubi-output-mapping/released.toml`, and a changed version, or a new one not recorded, fails the
//! build. A change to a schema's fields is a new version; the old one moves to `retired/` and
//! stays, so contracts signed on it keep resolving (or are held with the version to re-sign on).
//! Record a new version deliberately with `KYUBI_WRITE_RELEASED=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use kyubi_output_mapping::{Central, EdgeSchema, Library, RETIRED, Settings};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn edge() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/edge")
}

/// Every schema file shipped, current and retired, read without the central check (a retired
/// version may no longer satisfy today's central schema; it is still a released version).
fn shipped() -> Vec<(PathBuf, EdgeSchema)> {
    let mut out = Vec::new();
    for dir in [edge(), edge().join(RETIRED)] {
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "toml"))
            .collect();
        files.sort();
        for path in files {
            let schema: EdgeSchema = toml::from_str(&std::fs::read_to_string(&path).unwrap())
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            out.push((path, schema));
        }
    }
    out
}

#[test]
fn a_released_edge_schema_version_never_changes() {
    let record = Path::new(env!("CARGO_MANIFEST_DIR")).join("released.toml");
    let mut found: BTreeMap<String, String> = shipped()
        .iter()
        .map(|(_, s)| (s.cite(), s.fingerprint()))
        .collect();
    // Content released under a version's name by mistake: its own fingerprint, recorded with
    // the version that holds it.
    for (_, schema) in shipped() {
        for replaced in &schema.replaces {
            for fingerprint in &replaced.shipped {
                found.insert(format!("{}#{fingerprint}", replaced.base), schema.cite());
            }
        }
    }
    if std::env::var_os("KYUBI_WRITE_RELEASED").is_some() {
        let mut text = String::from(
            "# The canonical fingerprint of every released edge schema version (current and retired):\n\
             # a released version never changes (crates/kyubi-output-mapping/tests/released.rs).\n",
        );
        for (cite, fingerprint) in &found {
            text.push_str(&format!("{cite:?} = {fingerprint:?}\n"));
        }
        std::fs::write(&record, text).unwrap();
    }
    let recorded: BTreeMap<String, String> =
        toml::from_str(&std::fs::read_to_string(&record).unwrap()).unwrap();
    for (cite, fingerprint) in &found {
        match recorded.get(cite) {
            Some(kept) => assert_eq!(
                kept, fingerprint,
                "{cite} changed after it was released: make a new version and retire this one"
            ),
            None => panic!("{cite} is not recorded as released (KYUBI_WRITE_RELEASED=1)"),
        }
    }
    for cite in recorded.keys() {
        assert!(
            found.contains_key(cite),
            "{cite} was released and is gone: a retired version stays in retired/"
        );
    }
}

/// Every retired version is kept: it reads under today's central schema, or the library lists
/// it as unread with why, and a contract on it is told the version to re-sign on. Every current
/// version reads, and each one that replaces another names a version that is kept.
#[test]
fn every_retired_version_resolves_or_says_which_version_to_re_sign_on() {
    let central = Central::shipped().unwrap();
    let settings = Settings::shipped().unwrap();
    let library = Library::load(&edge(), &central, &settings).unwrap();
    for (path, schema) in shipped() {
        let retired = path.parent().is_some_and(|p| p.ends_with(RETIRED));
        let cite = schema.cite();
        match library.resolve(&cite) {
            Ok(kept) => assert_eq!(kept.fingerprint(), schema.fingerprint(), "{cite}"),
            Err(why) => {
                assert!(retired, "the current {cite} does not read: {why}");
                assert!(
                    library
                        .unread()
                        .iter()
                        .any(|u| u.cite.as_deref() == Some(&cite)),
                    "{cite} is neither read nor listed as unread"
                );
                assert!(
                    why.to_string().contains("re-sign on"),
                    "{cite}: a contract on it is not told what to re-sign on: {why}"
                );
            }
        }
    }
    for current in shipped()
        .iter()
        .filter(|(p, _)| !p.parent().is_some_and(|d| d.ends_with(RETIRED)))
    {
        for replaced in &current.1.replaces {
            assert!(
                shipped().iter().any(|(_, s)| s.cite() == replaced.base),
                "{} replaces {}, which is not kept",
                current.1.cite(),
                replaced.base
            );
        }
    }
}

/// Two contents were shipped under one version's name (a change released without a new
/// version): a contract naming the version without a fingerprint is read as the content
/// released first (what a site signed); one pinned to the later content resolves to the
/// version that holds it.
#[test]
fn content_shipped_under_an_old_name_resolves_to_the_version_that_holds_it() {
    let central = Central::shipped().unwrap();
    let settings = Settings::shipped().unwrap();
    let library = Library::load(&edge(), &central, &settings).unwrap();
    let mut checked = 0;
    for (_, holder) in shipped() {
        for replaced in &holder.replaces {
            for fingerprint in &replaced.shipped {
                let pinned = format!("{}#{fingerprint}", replaced.base);
                let resolved = library.resolve(&pinned).unwrap();
                assert_eq!(resolved.cite(), holder.cite(), "{pinned}");
                // Without a fingerprint: the content released first, never the later one.
                match library.resolve(&replaced.base) {
                    Ok(first) => assert_ne!(&first.fingerprint(), fingerprint, "{}", replaced.base),
                    Err(why) => assert!(why.to_string().contains("re-sign on"), "{why}"),
                }
                checked += 1;
            }
        }
    }
    assert!(
        checked > 0,
        "no content shipped under an old name is recorded"
    );
    // A fingerprint that is neither the version nor recorded as shipped is refused.
    let current = library.get("kafka-json").unwrap();
    let forged = format!("{}#{}", current.cite(), "0".repeat(64));
    assert!(library.resolve(&forged).is_err());
}
