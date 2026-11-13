//! The actual CLI retains evidence and answers without needing a live WAL.
use std::path::Path;
fn command(config: &Path, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .arg("--config")
        .arg(config)
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?)
}
#[test]
fn unknown_evidence_revisions_and_human_answers_never_apply_mapping()
-> Result<(), Box<dyn std::error::Error>> {
    let demo = tempfile::tempdir()?;
    let config = demo.path().join("channels.toml");
    let state = demo.path().join("state");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid=\"finding-test\"\nstate_dir={}\nlog_dir={}\n",
            serde_json::to_string(&state)?,
            serde_json::to_string(&state.join("raw"))?
        ),
    )?;
    let folder = demo.path().join("files");
    std::fs::create_dir(&folder)?;
    std::fs::write(folder.join("unknown.bin"), b"\0\xfforiginal")?;
    let folder_arg = folder.to_str().ok_or("Non-UTF8 fixture path")?;
    command(&config, &["names", "add-place", "backup", folder_arg])?;
    assert!(command(&config, &["names", "found"])?.contains("1 new file revisions"));
    assert!(command(&config, &["names", "found"])?.contains("0 new file revisions"));
    let missing = command(&config, &["names", "missing"])?;
    let id = missing.split(" | ").next().ok_or("Missing request")?;
    command(
        &config,
        &[
            "names",
            "answer",
            id,
            "--by",
            "Joe",
            "--text",
            "Maintenance holds the export",
        ],
    )?;
    let answers = command(&config, &["names", "answers"])?;
    assert!(
        answers.contains("proposal only")
            && answers.contains("Joe")
            && answers.contains("Maintenance holds")
    );
    std::fs::write(folder.join("unknown.bin"), b"changed original")?;
    assert!(command(&config, &["names", "found"])?.contains("1 new file revisions"));
    assert!(!state.join("mapping.csv").exists());
    assert!(!state.join("raw").exists());
    let evidence: Vec<_> = std::fs::read_dir(state.join("source-names/evidence"))?.collect();
    assert_eq!(evidence.len(), 2);
    Ok(())
}
