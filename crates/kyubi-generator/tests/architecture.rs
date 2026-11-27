//! The installed packs own the vocabulary shared by generators and their consumers.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use proc_macro2::{TokenStream, TokenTree};
use regex::Regex;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

fn files(dir: &Path, paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            files(&entry.path(), paths);
        } else if entry.file_type().unwrap().is_file() {
            paths.push(entry.path());
        }
    }
}

fn strings(value: &Value, words: &mut BTreeSet<String>) {
    match value {
        Value::String(s) => {
            words.insert(s.clone());
        }
        Value::Array(a) => a.iter().for_each(|v| strings(v, words)),
        Value::Object(o) => o.values().for_each(|v| strings(v, words)),
        _ => {}
    }
}

fn forbidden(root: &Path) -> BTreeSet<String> {
    let mut words = BTreeSet::new();
    let mut paths = Vec::new();
    files(&root.join("context/dictionary"), &mut paths);
    for path in paths
        .iter()
        .filter(|p| p.file_name().is_some_and(|n| n == "pack.json"))
    {
        let pack: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        for field in ["kinds", "meanings", "widgets"] {
            let map = pack[field].as_object().unwrap();
            words.extend(map.keys().cloned());
            if field != "kinds" {
                map.values().for_each(|v| strings(v, &mut words));
            }
        }
        strings(&pack["policy"], &mut words);
        for symbol in pack["symbols"].as_object().unwrap().values() {
            strings(&symbol["status"], &mut words);
        }
    }
    paths.clear();
    files(&root.join("context/schema"), &mut paths);
    for path in paths
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
    {
        let pack: toml::Value = toml::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        if let Some(links) = pack.get("links").and_then(toml::Value::as_table) {
            for (id, link) in links {
                words.insert(id.clone());
                for direction in ["forward", "back"] {
                    words.insert(link[direction].as_str().unwrap().to_owned());
                }
            }
        }
    }
    let component = Regex::new(r#""type"\s*:\s*"([\w-]+\.[\w.-]+)""#).unwrap();
    let mapped_component_or_property = Regex::new(r#""((?:ia|props)\.[\w.-]+)""#).unwrap();
    let provider = Regex::new(r#""\[([A-Za-z][\w -]*)\](/?[A-Za-z][\w /-]*/)?"#).unwrap();
    paths.clear();
    files(&root.join("generate/packs"), &mut paths);
    for path in paths
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "json" || e == "toml"))
    {
        let text = fs::read_to_string(path).unwrap();
        if path.file_name().is_some_and(|name| name == "pack.toml") {
            for capture in mapped_component_or_property.captures_iter(&text) {
                words.insert(capture[1].to_owned());
            }
            let pack: toml::Value = toml::from_str(&text).unwrap();
            if let Some(values) = pack.get("values").and_then(toml::Value::as_table) {
                for (key, value) in values {
                    if (key.contains("provider") || key.contains("path") || key.contains("prefix"))
                        && let Some(word) = value.as_str().filter(|s| !s.is_empty())
                    {
                        words.insert(word.to_owned());
                    }
                }
            }
        }
        words.extend(component.captures_iter(&text).map(|c| c[1].to_owned()));
        if path.extension().is_some_and(|e| e == "json") {
            for c in provider.captures_iter(&text) {
                words.insert(c[1].to_owned());
                words.insert(c[0][1..].to_owned());
            }
        }
    }
    words
}

fn scan(tokens: TokenStream, forbidden: &BTreeSet<String>, hits: &mut BTreeSet<String>) {
    for token in tokens {
        match token {
            TokenTree::Group(g) => scan(g.stream(), forbidden, hits),
            TokenTree::Literal(l) => {
                if let Ok(lit) = syn::parse_str::<syn::LitStr>(&l.to_string()) {
                    let value = lit.value();
                    if forbidden.contains(&value) {
                        hits.insert(value);
                    }
                }
            }
            _ => {}
        }
    }
}

#[test]
fn generator_source_has_no_pack_vocabulary_literals() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let words = forbidden(&root);
    assert!(!words.is_empty());
    let mut paths = Vec::new();
    for name in ["kyubi-generator", "kyubi-role-generate"] {
        files(&root.join("crates").join(name).join("src"), &mut paths);
    }
    for p in paths
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
    {
        let mut hits = BTreeSet::new();
        scan(
            fs::read_to_string(p).unwrap().parse().unwrap(),
            &words,
            &mut hits,
        );
        assert!(
            hits.is_empty(),
            "{} contains pack literals {hits:?}",
            p.display()
        );
    }
}
