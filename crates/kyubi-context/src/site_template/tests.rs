#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use std::path::PathBuf;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn ids(folder: &str, key: &str) -> BTreeSet<String> {
    std::fs::read_dir(root().join(folder))
        .unwrap()
        .filter_map(|e| {
            let path = e.unwrap().path();
            let text = std::fs::read_to_string(path.join("starter.toml"))
                .or_else(|_| std::fs::read_to_string(&path))
                .ok()?;
            let value: toml::Value = toml::from_str(&text).ok()?;
            value.get(key)?.as_str().map(str::to_owned)
        })
        .collect()
}

fn known() -> Known {
    Known {
        schemas: ids("context/schema", "id"),
        naming: ids("context/naming", "id"),
        ontologies: ids("context/dictionary", "id"),
        starters: ids("deploy/starters", "name"),
    }
}

fn limits() -> Limits {
    Limits {
        folder_bytes: NonZeroUsize::new(256 * 1024).unwrap(),
        templates: NonZeroUsize::new(200).unwrap(),
        items: 32,
        text_chars: 240,
    }
}

#[test]
fn every_shipped_template_loads_against_the_shipped_packs() {
    let (templates, left_out) = load(&[&root().join("context/templates")], &known(), limits());
    assert_eq!(left_out, vec![]);
    let names: Vec<_> = templates.values().map(|t| t.label.as_str()).collect();
    for wanted in [
        "Water and wastewater",
        "Packaging line",
        "Discrete machining",
        "Utilities and energy",
        "Buildings and HVAC",
        "Empty",
    ] {
        assert!(names.contains(&wanted), "{wanted} missing from {names:?}");
    }
    let empty = &templates["empty"];
    assert!(empty.schema.is_none() && empty.sources.is_empty() && empty.rules.is_empty());
    assert!(
        templates
            .values()
            .filter(|t| t.id != "empty")
            .all(|t| !t.samples.is_empty() && !t.rules.is_empty())
    );
}

#[test]
fn a_broken_template_is_left_out_with_its_reason_and_the_others_load() {
    let dir = std::env::temp_dir().join(format!("kyubi-templates-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let base = "label = \"L\"\ndescription = \"D\"\n";
    for (file, text) in [
        (
            "a-ok.toml",
            format!("id = \"ours\"\n{base}schema = \"isa95\"\n"),
        ),
        (
            "b-schema.toml",
            format!("id = \"b\"\n{base}schema = \"no-such\"\n"),
        ),
        (
            "c-starter.toml",
            format!("id = \"c\"\n{base}stack = [\"bitcoin-miner\"]\n"),
        ),
        (
            "d-field.toml",
            format!("id = \"d\"\n{base}colour = \"red\"\n"),
        ),
        ("e-id.toml", format!("id = \"Not An Id\"\n{base}")),
        (
            "f-adapter.toml",
            format!("id = \"f\"\n{base}sources = [\"../../etc\"]\n"),
        ),
        (
            "g-text.toml",
            format!("id = \"g\"\n{base}samples = [\"{}\"]\n", "x".repeat(500)),
        ),
    ] {
        std::fs::write(dir.join(file), text).unwrap();
    }
    let (templates, left_out) = load(&[&dir], &known(), limits());
    assert_eq!(templates.keys().collect::<Vec<_>>(), vec!["ours"]);
    assert_eq!(left_out.len(), 6, "{left_out:?}");
    assert!(left_out.iter().any(|(_, why)| why.contains("no-such")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_site_template_with_a_shipped_id_replaces_it() {
    let dir = std::env::temp_dir().join(format!("kyubi-own-templates-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ours.toml"), "id = \"packaging-line\"\nlabel = \"Our packaging standard\"\ndescription = \"Our plants\"\nschema = \"isa95\"\n").unwrap();
    let (templates, _) = load(
        &[&root().join("context/templates"), &dir],
        &known(),
        limits(),
    );
    assert_eq!(templates["packaging-line"].label, "Our packaging standard");
    assert_eq!(templates.len(), 6);
    let _ = std::fs::remove_dir_all(&dir);
}
