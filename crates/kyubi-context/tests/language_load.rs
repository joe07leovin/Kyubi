//! Compare the established ontology matcher with two-language lookup on identical source parts.
#![allow(clippy::unwrap_used)]
use kyubi_context::dictionary_pack::{ConceptGroup, Dictionary};
use std::{
    hint::black_box, io::Write as _, num::NonZeroUsize, path::Path, process::Command, time::Instant,
};

#[test]
fn naming_twenty_thousand_points() {
    const MODE: &str = "KYUBI_LANGUAGE_LOAD_CASE";
    let Ok(mode) = std::env::var(MODE) else {
        for case in ["ontology", "two-languages"] {
            let binary = std::env::current_exe().unwrap();
            let mut cmd = if cfg!(target_os = "macos") {
                let mut timer = Command::new("/usr/bin/time");
                timer.arg("-l").arg(binary);
                timer
            } else {
                Command::new(binary)
            };
            let run = cmd
                .env(MODE, case)
                .args(["--exact", "naming_twenty_thousand_points", "--nocapture"])
                .output()
                .unwrap();
            assert!(
                run.status.success(),
                "{case}: {}",
                String::from_utf8_lossy(&run.stderr)
            );
            let stdout = String::from_utf8(run.stdout).unwrap();
            let result = stdout
                .lines()
                .find_map(|line| line.find("LANGUAGE LOAD ").map(|at| &line[at..]))
                .unwrap();
            let stderr = String::from_utf8(run.stderr).unwrap();
            let resident = stderr
                .lines()
                .find(|l| l.contains("maximum resident set size"))
                .and_then(|line| line.split_whitespace().next());
            if cfg!(target_os = "macos") {
                assert!(resident.is_some());
            }
            writeln!(
                std::io::stderr(),
                "{result} peak_process_bytes={}",
                resident.unwrap_or("unavailable")
            )
            .unwrap();
        }
        return;
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/dictionary");
    let mut dictionary = Dictionary::load(
        &root,
        &["ONT-001".into()],
        NonZeroUsize::new(1_048_576).unwrap(),
    )
    .unwrap();
    let id = dictionary
        .concept_ids
        .id(ConceptGroup::EquipmentClass, "centrifugal-pump")
        .unwrap();
    let tags = ["de".to_owned(), "en".to_owned()];
    let words = tags
        .each_ref()
        .map(|tag| dictionary.wording(tag, id).unwrap().label.clone());
    let indexed = mode == "two-languages";
    if indexed {
        let signed = dictionary.wording(&tags[0], id).unwrap().clone();
        dictionary.set_accepted_words(&tags[0], [(id, signed.label, signed.synonyms)]);
    }
    let points = 20_000;
    let started = Instant::now();
    let mut matches = 0;
    for i in 0..points {
        let word = black_box(&words[i % words.len()]);
        let found = if indexed {
            dictionary
                .source_word(&tags, word)
                .is_some_and(|(_, ids)| ids.contains(&id))
        } else {
            dictionary.ontology.suggest_class(None, word).as_deref() == Some("centrifugal-pump")
        };
        matches += usize::from(found);
    }
    let elapsed = started.elapsed();
    if indexed {
        assert_eq!(matches, points);
    }
    println!(
        "LANGUAGE LOAD {mode} points={points} matched={matches} elapsed_us={}",
        elapsed.as_micros()
    );
}
