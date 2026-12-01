//! Compare the established ontology matcher with two-language lookup on identical source parts.
#![allow(clippy::unwrap_used)]
use kyubi_context::dictionary_pack::{ConceptGroup, Dictionary, WordSource};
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
                .args([
                    "--exact",
                    &*own_test!("naming_twenty_thousand_points"),
                    "--nocapture",
                ])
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
                // The whole process, dictionary and index included, stays under a stated peak.
                let bytes: u64 = resident.unwrap().parse().unwrap();
                assert!(bytes < 1 << 30, "{case}: peak {bytes} bytes");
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
        dictionary.set_accepted_words(
            &tags[0],
            [(id, signed.label, signed.synonyms, WordSource::Signed)],
        );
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
    // Twenty thousand lookups: well inside a second in a release build; the bound is for a debug
    // build on a busy machine, and a lookup that scans every word misses it by far.
    assert!(elapsed < std::time::Duration::from_secs(10), "{elapsed:?}");
    if indexed {
        assert_eq!(matches, points);
    }
    println!(
        "LANGUAGE LOAD {mode} points={points} matched={matches} elapsed_us={}",
        elapsed.as_micros()
    );
}

/// A large language file (every meaning of the shipped dictionary with a hundred words each) loads
/// within a stated time, every word lands in the one index, and a file over the byte budget is
/// refused before it is held: the memory a language file can take is the budget's.
#[test]
fn a_large_language_file_loads_within_its_bound_and_an_oversized_one_is_refused() {
    use std::fmt::Write as _;
    const WORDS_EACH: usize = 100;
    // Generous for a debug build on a busy machine; a quadratic index build misses it by far.
    const BOUND: std::time::Duration = std::time::Duration::from_secs(30);
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/dictionary");
    let base = Dictionary::load(
        &shipped,
        &["ONT-001".into()],
        NonZeroUsize::new(1_048_576).unwrap(),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    for entry in walk(&shipped) {
        let to = dir.path().join(entry.strip_prefix(&shipped).unwrap());
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(&entry, to).unwrap();
    }
    let mut file = String::from(
        "language = \"xx\"\nname = \"Load\"\ndictionary = \"ONT-001\"\n\n[fold]\ncase = true\nstrip_marks = [\"Latin\"]\nreplace = []\nseparators = [\"_\", \" \"]\n",
    );
    let mut spellings = 0;
    for (id, group, _) in base.concept_ids.after(None) {
        let table = match group {
            ConceptGroup::EquipmentClass => "equipment_classes",
            ConceptGroup::SignalProperty => "signal_properties",
            _ => continue,
        };
        let words: Vec<String> = (0..WORDS_EACH).map(|k| format!("\"w{id}x{k}\"")).collect();
        write!(
            file,
            "\n[[{table}]]\nid = {id}\nlabel = \"Wort {id}\"\nsynonyms = [{}]\n",
            words.join(", ")
        )
        .unwrap();
        spellings += WORDS_EACH + 1;
    }
    std::fs::write(dir.path().join("languages/xx.toml"), &file).unwrap();
    let budget = NonZeroUsize::new(8 * 1_048_576).unwrap();
    let started = Instant::now();
    let mut dictionary = Dictionary::load(dir.path(), &["ONT-001".into()], budget).unwrap();
    let rows: Vec<_> = base
        .concept_ids
        .after(None)
        .filter_map(|(id, _, _)| {
            let w = dictionary.wording("xx", id)?;
            Some((id, w.label.clone(), w.synonyms.clone(), WordSource::Signed))
        })
        .collect();
    assert!(dictionary.set_accepted_words("xx", rows).is_empty());
    let elapsed = started.elapsed();
    assert!(elapsed < BOUND, "{spellings} words took {elapsed:?}");
    let (first, _, _) = base
        .concept_ids
        .after(None)
        .find(|(_, group, _)| group.named_by_words())
        .unwrap();
    assert!(
        dictionary
            .concepts_for_word("xx", &format!("W{first}X7"))
            .is_some_and(|ids| ids.contains(&first))
    );
    writeln!(
        std::io::stderr(),
        "LANGUAGE FILE words={spellings} bytes={} load_and_index_us={}",
        file.len(),
        elapsed.as_micros()
    )
    .unwrap();
    // Over the byte budget: refused, never read in full.
    let small = NonZeroUsize::new(file.len() / 2).unwrap();
    assert!(Dictionary::load(dir.path(), &["ONT-001".into()], small).is_err());
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found
}
