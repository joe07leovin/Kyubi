//! Provision the release packs, then read them through the collector's normal settings path.
use kyubi_collector::channels::Channels;
use std::{path::Path, process::Command, time::Instant};

#[test]
fn six_packs_in_the_running_engine() -> anyhow::Result<()> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ontology = repo.join("ontology");
    let mut packs: Vec<_> = std::fs::read_dir(ontology.join("packs"))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|entry| entry.path().join("pack.json").is_file())
        .map(|entry| entry.file_name())
        .collect();
    packs.sort();
    assert!(packs.len() >= 6);
    let folder = tempfile::tempdir()?;
    let config = folder.path().join("settings.toml");
    let site = folder.path().join("site");
    let evidence = folder.path().join("tags.csv");
    std::fs::write(&config, "")?;
    std::fs::write(
        &evidence,
        "equipment_class\naed-4a32920c5cb652b6\nZylotronxyz\n",
    )?;
    let python = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
        .expect("set KYUBI_TEST_PLUGIN_PYTHON to the configured Python fixture runtime");
    let command = |args: &[&str]| -> anyhow::Result<Command> {
        let mut cmd = Command::new(&python);
        cmd.arg("-B")
            .arg(ontology.join("site_packs.py"))
            .arg("--site")
            .arg(&site)
            .args(args);
        Ok(cmd)
    };
    assert!(
        command(&["setup", "--new-config"])?
            .arg(&config)
            .arg("--packs")
            .args(&packs)
            .status()?
            .success()
    );
    assert!(
        command(&["sync", "--tags"])?
            .arg(&evidence)
            .status()?
            .success()
    );
    let samples = {
        let db = rusqlite::Connection::open_with_flags(
            site.join("ontology.sqlite"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let mut select =
            db.prepare("SELECT name,axis FROM entry WHERE pack=? ORDER BY name LIMIT 1")?;
        packs
            .iter()
            .map(|pack| {
                select.query_row([pack.to_string_lossy().as_ref()], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
            })
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let start = Instant::now();
    let channels = Channels::load(&config)?;
    let index = channels.site_vocabulary.expect("configured site index");
    for (name, axis) in samples {
        assert!(
            index
                .terms(&name, Some(&axis), 32)?
                .iter()
                .any(|t| t.name == name),
            "{name} missing"
        );
    }
    assert!(
        index
            .for_question("Show AED", 16)?
            .iter()
            .any(|t| t.name == "aed-4a32920c5cb652b6")
    );
    let ranked = index.terms("", Some("equipment_classes"), 32)?;
    assert!(
        ranked
            .iter()
            .any(|t| t.name == "aed-4a32920c5cb652b6" && t.hits > 0)
    );
    let found = index.terms("ahu", None, 32)?;
    assert!(found.iter().any(|t| t.hits == 0));
    assert!(!index.broader("aed-4a32920c5cb652b6", 8)?.is_empty());
    assert!(
        index
            .proposals(32)?
            .1
            .iter()
            .any(|(tag, _)| tag == "Zylotronxyz")
    );
    let elapsed = start.elapsed();
    // Record the reader process separately from the provisioning subprocess.
    let pid = std::process::id().to_string();
    let memory = if cfg!(windows) {
        Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Process -Id {pid}).WorkingSet64 / 1KB"),
            ])
            .output()?
    } else {
        Command::new("ps")
            .args(["-o", "rss=", "-p", &pid])
            .output()?
    };
    anyhow::ensure!(memory.status.success(), "could not sample engine RSS");
    let rss = String::from_utf8(memory.stdout)?;
    println!(
        "ENGINE PACK LOAD | {} packs | configuration, ranked lookup, dormant search, relationships and inbox | {:?} | {} KiB reader RSS",
        packs.len(),
        elapsed,
        rss.trim()
    );
    assert!(
        command(&[
            "approve",
            "Zylotronxyz",
            "equipment_classes",
            "site-zylotron"
        ])?
        .status()?
        .success()
    );
    assert_eq!(index.proposals(32)?.0, 0);
    assert!(
        index
            .for_question("site zylotron", 16)?
            .iter()
            .any(|term| term.name == "site-zylotron")
    );
    Ok(())
}
