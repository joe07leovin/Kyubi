//! The deploy bundle end to end: the shipped pack and starters render a sample site the same way
//! every time; hostile names, planted secrets and hostile packs are refused before a file is
//! written; a 1,000-source site renders within the measured time.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kyubi_role_deploy::{Plan, Request, plan_bundle};

/// A change that makes a plan hostile.
type Change = Box<dyn Fn(&mut Plan)>;

fn deploy() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy")
}

fn sample() -> Plan {
    serde_json::from_str(include_str!("../../../deploy/examples/press-shop.json")).unwrap()
}

fn request(plan: Plan) -> Request {
    Request {
        plan,
        packs: deploy(),
        pack: None,
        starters: vec!["historian".into(), "dashboards".into()],
    }
}

fn files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                out.push((path.strip_prefix(folder).unwrap().to_path_buf(), bytes));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn the_same_plan_gives_byte_identical_bundles() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    plan_bundle(&request(sample()), &a).unwrap();
    // Starters in another order, lists in another order: the same files.
    let mut shuffled = sample();
    shuffled.sources.reverse();
    shuffled.machine_kinds.reverse();
    let mut again = request(shuffled);
    again.starters.reverse();
    plan_bundle(&again, &b).unwrap();
    let (fa, fb) = (files(&a), files(&b));
    assert_eq!(fa, fb);
    let names: Vec<String> = fa.iter().map(|(p, _)| p.display().to_string()).collect();
    for expected in [
        "compose/compose.yaml",
        "helm/values.yaml",
        "ansible/site.yml",
        "terraform/main.tf",
        "firewall/rules.csv",
        "kyubi/outputs.toml",
        "starters/historian/init.sql",
        "starters/dashboards/dashboards/press.json",
        "starters/dashboards/dashboards/oven.json",
        "plan.json",
    ] {
        assert!(
            names.iter().any(|n| n.replace('\\', "/") == expected),
            "{expected} in {names:?}"
        );
    }
    // The plan written into the bundle replays to the same files.
    let replay = dir.path().join("c");
    plan_bundle(&request(Plan::read(&a.join("plan.json")).unwrap()), &replay).unwrap();
    assert_eq!(files(&replay), fa);
}

#[test]
fn starters_are_pinned_licensed_and_configured_from_the_plan() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("b");
    plan_bundle(&request(sample()), &out).unwrap();
    let compose = std::fs::read_to_string(out.join("compose/compose.yaml")).unwrap();
    assert!(compose.contains("timescale/timescaledb@sha256:"));
    assert!(compose.contains("grafana/grafana-oss@sha256:"));
    assert!(!compose.contains(":latest"));
    // The dashboards are published; the historian is reached from this box only.
    assert!(compose.contains("\"3000:3000\""));
    assert!(compose.contains("\"127.0.0.1:5432:5432\""));
    assert!(!compose.contains("\"5432:5432\""));
    let sql = std::fs::read_to_string(out.join("starters/historian/init.sql")).unwrap();
    assert!(sql.contains("CREATE TABLE IF NOT EXISTS \"press\""));
    assert!(sql.contains("CREATE TABLE IF NOT EXISTS \"oven\""));
    assert!(sql.contains("INTERVAL '400 days'"));
    let outputs = std::fs::read_to_string(out.join("kyubi/outputs.toml")).unwrap();
    assert!(outputs.contains("adapter = \"native-postgres\""));
    let about = std::fs::read_to_string(out.join("BUNDLE.md")).unwrap();
    assert!(about.contains("AGPL-3.0") && about.contains("Timescale License"));
    let dashboard: serde_json::Value = serde_json::from_slice(
        &std::fs::read(out.join("starters/dashboards/dashboards/press.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(dashboard["panels"].as_array().unwrap().len(), 3);
}

#[test]
fn hostile_names_are_refused_before_a_file_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let hostile: Vec<Change> = vec![
        Box::new(|p| p.site_id = "../../etc".into()),
        Box::new(|p| p.edge = "a\nb".into()),
        Box::new(|p| p.site = "Hall\nservices: {}".into()),
        Box::new(|p| p.site = "x".repeat(201)),
        Box::new(|p| p.sources[0].name = "press\": evil".into()),
        Box::new(|p| p.sources[0].name = "p".repeat(64)),
        Box::new(|p| p.sources[0].host = "10.0.0.1\"; rm -rf /".into()),
        Box::new(|p| p.sources[0].adapter = "native modbus".into()),
        Box::new(|p| p.machine_kinds[0].name = "press\"; DROP TABLE x; --".into()),
        Box::new(|p| p.machine_kinds[0].measures = vec!["force'); --".into()]),
        Box::new(|p| p.retention_days = 0),
        Box::new(|p| p.sources[1].name = p.sources[0].name.clone()),
    ];
    for (at, change) in hostile.iter().enumerate() {
        let mut plan = sample();
        change(&mut plan);
        let out = dir.path().join(format!("h{at}"));
        assert!(plan_bundle(&request(plan), &out).is_err(), "case {at}");
        assert!(!out.exists(), "case {at} left files behind");
    }
}

#[test]
fn quoted_free_text_never_breaks_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut plan = sample();
    plan.site = "Hall \"2\" # not: a key, ${X} {{ y }}".into();
    let out = dir.path().join("b");
    plan_bundle(&request(plan), &out).unwrap();
    let compose = std::fs::read_to_string(out.join("compose/compose.yaml")).unwrap();
    assert!(compose.contains(r#""Hall \"2\" # not: a key, ${X} {{ y }}""#));
}

#[test]
fn a_secret_value_never_reaches_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let planted = "hunter2-correct-horse";
    // As a source's secret: only references are accepted.
    let mut plan = sample();
    plan.sources[0].secrets = vec![planted.into()];
    assert!(plan_bundle(&request(plan), &dir.path().join("a")).is_err());
    // Inside free text shaped like a password.
    let mut plan = sample();
    plan.site = format!("password={planted}");
    assert!(plan_bundle(&request(plan), &dir.path().join("b")).is_err());
    // In a pack that hard-codes one.
    let pack = hostile_pack(
        dir.path(),
        "evil",
        "db:\n  password: {{ site_id }}x\n  token: \"abc123\"\n",
    );
    let mut r = request(sample());
    r.pack = Some(pack);
    let err = plan_bundle(&r, &dir.path().join("c")).unwrap_err();
    assert!(format!("{err:#}").contains("secret"), "{err:#}");
    // A private key in a starter's file.
    let pack = hostile_pack(
        dir.path(),
        "key",
        "-----BEGIN PRIVATE KEY-----\nMIIB\n-----END PRIVATE KEY-----\n",
    );
    let mut r = request(sample());
    r.pack = Some(pack);
    assert!(plan_bundle(&r, &dir.path().join("d")).is_err());
    // And a good bundle holds the reference, never the value.
    let out = dir.path().join("e");
    plan_bundle(&request(sample()), &out).unwrap();
    for (path, bytes) in files(&out) {
        let text = String::from_utf8(bytes).unwrap();
        assert!(!text.contains(planted), "{}", path.display());
    }
    for name in ["a", "b", "c", "d"] {
        assert!(!dir.path().join(name).exists());
    }
}

fn hostile_pack(root: &Path, name: &str, template: &str) -> PathBuf {
    hostile_pack_with(root, name, template, "out.txt", None)
}

fn hostile_pack_with(
    root: &Path,
    name: &str,
    template: &str,
    out: &str,
    each: Option<&str>,
) -> PathBuf {
    let folder = root.join(format!("pack-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("t.txt"), template).unwrap();
    let each = each.map(|e| format!("each = {e:?}\n")).unwrap_or_default();
    std::fs::write(
        folder.join("pack.toml"),
        format!(
            "name = {name:?}\nversion = \"1\"\nlicence = \"MIT\"\ndescription = \"test\"\n[[file]]\ntemplate = \"t.txt\"\nout = {out:?}\n{each}"
        ),
    )
    .unwrap();
    folder
}

#[test]
fn broken_or_hostile_packs_are_refused_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let cases: Vec<(&str, PathBuf, &str)> = vec![
        ("escape", hostile_pack_with(dir.path(), "escape", "x", "../outside.txt", None), "leaves the bundle"),
        ("absolute", hostile_pack_with(dir.path(), "absolute", "x", "/etc/passwd", None), "leaves the bundle"),
        (
            "placeholder-escape",
            hostile_pack_with(dir.path(), "pe", "x", "{{ site }}.txt", None),
            "holds",
        ),
        ("unknown", hostile_pack(dir.path(), "unknown", "{{ nothing_here }}"), "unknown placeholder"),
        ("unclosed", hostile_pack(dir.path(), "unclosed", "{{#each sources as s}} x"), "not closed"),
        (
            "oversized",
            hostile_pack(dir.path(), "oversized", &"{{#each sources as s}}{{#each sources as t}}xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx{{/each}}{{/each}}".repeat(40_000)),
            "",
        ),
        (
            "twice",
            hostile_pack_with(dir.path(), "twice", "x", "same.txt", Some("sources as s")),
            "two files",
        ),
    ];
    for (at, (what, pack, reason)) in cases.into_iter().enumerate() {
        let mut r = request(sample());
        r.pack = Some(pack);
        let out = dir.path().join(format!("o{at}"));
        let err = plan_bundle(&r, &out).expect_err(what);
        assert!(format!("{err:#}").contains(reason), "{what}: {err:#}");
        assert!(!out.exists(), "{what} left files behind");
    }
    assert!(!dir.path().join("outside.txt").exists());
}

#[test]
fn a_starter_without_a_pinned_image_or_licence_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let good = std::fs::read_to_string(deploy().join("starters/historian/starter.toml")).unwrap();
    for (what, from, to) in [
        ("tag", "digest = \"sha256:", "digest = \"latest:"),
        (
            "licence",
            "licence = \"TimescaleDB",
            "licence = \"\"\nx = \"",
        ),
        (
            "mount",
            "\"init.sql\" = \"/docker",
            "\"../../etc/passwd\" = \"/docker",
        ),
    ] {
        let folder = dir.path().join(what);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(
            deploy().join("starters/historian/init.sql"),
            folder.join("init.sql"),
        )
        .unwrap();
        assert!(good.contains(from), "{what}");
        std::fs::write(folder.join("starter.toml"), good.replacen(from, to, 1)).unwrap();
        let mut r = request(sample());
        r.starters = vec![folder.display().to_string()];
        assert!(
            plan_bundle(&r, &dir.path().join(format!("{what}-out"))).is_err(),
            "{what}"
        );
    }
}

#[test]
fn an_existing_folder_is_never_written_into() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("keep.txt"), "mine").unwrap();
    assert!(plan_bundle(&request(sample()), dir.path()).is_err());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("keep.txt")).unwrap(),
        "mine"
    );
}

/// The load case: 1,000 sources and 50 machine kinds of 20 measures each. The time is printed
/// for the lane's Result; the bound is wide so a slow CI box still passes.
#[test]
fn a_thousand_source_site_renders_in_time() {
    let mut plan = sample();
    plan.sources = (0..1000)
        .map(|i| kyubi_role_deploy::Endpoint {
            name: format!("source-{i:04}"),
            adapter: "native-modbus".into(),
            host: format!("10.{}.{}.{}", i / 65536, (i / 256) % 256, i % 256),
            port: 502,
            secrets: vec![format!("secret://source-{i:04}-password")],
        })
        .collect();
    plan.machine_kinds = (0..50)
        .map(|k| kyubi_role_deploy::MachineKind {
            name: format!("kind-{k:02}"),
            measures: (0..20).map(|m| format!("measure-{m:02}")).collect(),
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let started = std::time::Instant::now();
    let written = plan_bundle(&request(plan), &dir.path().join("b")).unwrap();
    let took = started.elapsed();
    let bytes: usize = files(&dir.path().join("b"))
        .iter()
        .map(|(_, b)| b.len())
        .sum();
    println!("1,000 sources, 50 kinds: {written} files, {bytes} bytes in {took:?}");
    assert!(took < std::time::Duration::from_secs(30), "{took:?}");
}

#[test]
fn run_here_refuses_until_the_secret_files_are_there() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("b");
    plan_bundle(&request(sample()), &out).unwrap();
    let needed = std::fs::read_to_string(out.join("secrets/needed.txt")).unwrap();
    assert!(needed.contains("historian-password") && needed.contains("dashboards-admin-password"));
    let err = kyubi_role_deploy::run_here(&out).unwrap_err().to_string();
    assert!(err.contains("historian-user"), "{err}");
}
