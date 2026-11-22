//! `kyubi generate`: a pack's set written from the site with its digests, a folder that exists
//! refused, an unknown pack refused, and an Ignition export read back as evidence only.
#![cfg(feature = "generate")]
#![allow(clippy::unwrap_used)]
use std::process::Command;

fn kyubi(root: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .current_dir(root)
        .args(["--config", "channels.toml"])
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_set_is_written_once_with_its_digests_and_an_export_is_read_back_as_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("channels.toml"),
        format!(
            "[edge]\nid='press-shop'\nstate_dir={:?}\nlog_dir={:?}\n",
            root.join("state"),
            root.join("raw")
        ),
    )
    .unwrap();
    let out = kyubi(
        root,
        &["generate", "set", "--pack", "tag-list", "--out", "tags"],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let csv = std::fs::read_to_string(root.join("tags/tag-list.csv")).unwrap();
    assert!(csv.starts_with("name,machine,signal,device,address"));
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("tags/generated-set.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["pack"], "tag-list");
    assert_eq!(manifest["site"], "press-shop");
    assert_eq!(manifest["files"][0]["path"], "tag-list.csv");
    assert_eq!(manifest["files"][0]["bytes"], csv.len());
    // The same folder again, and a pack that is not there: refused, nothing written.
    let again = kyubi(
        root,
        &["generate", "set", "--pack", "tag-list", "--out", "tags"],
    );
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("exists already"));
    let unknown = kyubi(
        root,
        &["generate", "set", "--pack", "no-such-pack", "--out", "x"],
    );
    assert!(!unknown.status.success());
    assert!(!root.join("x").exists());
    // An Ignition export: evidence on standard output, the model untouched.
    let export = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../kyubi-generator/tests/golden/ignition-tags/ignition-tags.json");
    let out = kyubi(
        root,
        &[
            "generate",
            "import",
            "--pack",
            "ignition-tags",
            export.to_str().unwrap(),
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        said.contains("address\tpress-shop_line-1_press-3/speed\tns=2;s=Press3.Speed\t"),
        "{said}"
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("the model is unchanged"));
}
