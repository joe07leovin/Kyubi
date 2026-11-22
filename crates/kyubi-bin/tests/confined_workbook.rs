//! A workbook from outside is opened by a confined child of the program (kyubi-sandbox): the
//! import works as before, and a hostile file is refused with the reader's reason.
#![cfg(feature = "workbook")]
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
fn an_exported_workbook_is_imported_and_a_hostile_one_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("channels.toml"),
        format!(
            "[edge]\nid='confined'\nstate_dir={:?}\nlog_dir={:?}\n",
            root.join("state"),
            root.join("raw")
        ),
    )
    .unwrap();
    let out = kyubi(
        root,
        &[
            "mapping",
            "export",
            "--demo-plant",
            "--format",
            "xlsx",
            "--out",
            "draft.xlsx",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = kyubi(root, &["mapping", "import", "draft.xlsx", "--by", "ann"]);
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(said.contains("Nothing was stored"), "{said}");
    // Damaged workbooks: refused with the reader's own reason, nothing stored.
    let good = std::fs::read(root.join("draft.xlsx")).unwrap();
    for (name, bytes) in [
        (
            "noise.xlsx",
            (0..3000).map(|i| (i * 31 % 251) as u8).collect::<Vec<_>>(),
        ),
        ("cut.xlsx", good[..good.len() / 2].to_vec()),
    ] {
        std::fs::write(root.join(name), bytes).unwrap();
        let out = kyubi(root, &["mapping", "import", name, "--by", "ann"]);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success());
        assert!(said.contains("is not an .xlsx workbook"), "{said}");
        assert_eq!(
            said.matches("is not an .xlsx workbook").count(),
            1,
            "{said}"
        );
    }
}
