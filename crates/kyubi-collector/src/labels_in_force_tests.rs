use super::*;
use crate::definitions_log::Writing;
use kyubi_context::dictionary_pack::ConceptGroup;
use kyubi_context_contract::LabelSource;
use kyubi_engine_api as api;
use std::path::PathBuf;

/// A site of the test's own: its configuration and state folder.
fn site() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid = \"edge-test\"\nstate_dir = {:?}\n",
            dir.path().join("state")
        ),
    )
    .unwrap();
    (dir, config)
}

fn page() -> kyubi_core::Limit {
    kyubi_core::Limit::new(64).unwrap()
}

fn label(text: &str, source: LabelSource) -> ConceptLabel {
    ConceptLabel {
        concept: NonZeroU32::new(151).unwrap(),
        language: matches!(source, LabelSource::Output | LabelSource::Site).then(|| "pt".into()),
        text: text.into(),
        source,
    }
}

/// Every label record the log holds, oldest first.
fn records(config: &Path) -> Vec<LabelInForce> {
    crate::definitions_log::read(config, page())
        .unwrap()
        .iter()
        .filter_map(|row| row.record().open::<LabelInForce>())
        .map(Result::unwrap)
        .collect()
}

fn seal_at(log: &Writing, labels: &[ConceptLabel], now_ms: i64) -> BTreeMap<Key, i64> {
    seal(log, page(), labels, |_| LabelCause::Pack, now_ms).unwrap()
}

/// The first load seals the label in force with its load time (the label in force when Kyubi
/// first knew the meaning); a pack update that relabels is dated at its own sealed time, and
/// the earlier label's record stays for the readings before it.
#[test]
fn a_pack_relabel_is_dated_at_its_sealed_time_and_keeps_the_previous_label() {
    let (_dir, config) = site();
    let log = Writing::definitions(&config);
    let key = (NonZeroU32::new(151).unwrap(), None);
    let first = label("Temperature", LabelSource::Dictionary);
    assert_eq!(
        seal_at(&log, std::slice::from_ref(&first), 1_000)[&key],
        1_000
    );
    let relabel = label("Air temperature", LabelSource::Dictionary);
    assert_eq!(
        seal_at(&log, std::slice::from_ref(&relabel), 5_000)[&key],
        5_000
    );
    let sealed = records(&config);
    assert_eq!(
        sealed
            .iter()
            .map(|r| (r.text.as_str(), r.cause, r.at_ms))
            .collect::<Vec<_>>(),
        [
            ("Temperature", LabelCause::FirstLoad, 1_000),
            ("Air temperature", LabelCause::Pack, 5_000)
        ]
    );
    // The output that was down opens later with its backlog: the label's time is still 5 000.
    assert_eq!(seal_at(&log, &[relabel], 9_000)[&key], 5_000);
    assert_eq!(records(&config).len(), 2, "only what changes is sealed");
}

/// A restart (a new process: a new writer of the log) re-uses the sealed records: the same
/// labels seal nothing and keep their times; a label that comes back is a change again.
#[test]
fn a_restart_reuses_the_sealed_records() {
    let (_dir, config) = site();
    let labels = [
        label("Temperatura", LabelSource::Output),
        label("Temperature", LabelSource::Dictionary),
        // Two channels of one measure: one record.
        label("Temperatura", LabelSource::Output),
    ];
    let before = seal_at(&Writing::definitions(&config), &labels, 1_000);
    assert_eq!(records(&config).len(), 2);
    let after = seal_at(&Writing::definitions(&config), &labels, 7_000);
    assert_eq!(after, before);
    assert_eq!(records(&config).len(), 2, "a restart sealed again");
    // A clock that went back never dates a label before the one it follows.
    let changed = seal_at(
        &Writing::definitions(&config),
        &[label("Temperatura do ar", LabelSource::Output)],
        500,
    );
    assert_eq!(
        changed[&(NonZeroU32::new(151).unwrap(), Some("pt".into()))],
        1_000
    );
}

/// The site words one meaning in German (the output's language; until then the output showed
/// the dictionary's own label), then signs a decision that only adds a synonym and one that is
/// refused: the label stays, so its time does not move. The relabel itself is sealed as the
/// site's decision at the moment it came into force.
#[test]
fn a_refused_or_synonym_only_decision_never_moves_the_labels_time() {
    let (dir, config) = site();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let pack = crate::ontology::test_dictionary();
    let limit = std::num::NonZeroUsize::new(65_536).unwrap();
    let concept = NonZeroU32::new(20).unwrap();
    let (_, alias) = pack.concept_ids.name(concept).unwrap();
    let alias = alias.to_owned();
    let sign = |label: &str, synonyms: Vec<String>, refused: bool, at_ms: i64| {
        let base = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
        crate::site_language::SiteLanguage::load(&state, &pack.id, "de", base, limit)
            .unwrap()
            .append(api::SiteWordingDecision {
                language: "de".into(),
                refused,
                signed: api::WordingAcceptance {
                    by: "operator".into(),
                    at_ms,
                },
                rows: vec![api::ResolvedWording {
                    id: concept,
                    wording: api::LanguageWording {
                        group: api::LanguageTermGroup::EquipmentClass,
                        label: label.into(),
                        synonyms,
                        back: None,
                        base: false,
                        provenance: vec![],
                    },
                }],
            })
            .unwrap();
    };
    let cache = crate::site_language::SiteWordsCache::default();
    let log = Writing::definitions(&config);
    let in_force = |now_ms: i64| {
        let words =
            crate::site_language::site_words(&cache, &pack, &state, &config, limit).unwrap();
        let label = words
            .labels
            .concept_label(
                &words.dictionary,
                ConceptGroup::EquipmentClass,
                &alias,
                Some("de"),
            )
            .unwrap();
        let times = seal(
            &log,
            page(),
            std::slice::from_ref(&label),
            cause_in(&words.dictionary),
            now_ms,
        )
        .unwrap();
        let at = times[&(concept, label.language.clone())];
        (label.text, label.language, at)
    };
    // No word of the site yet: the dictionary's own label, in no language.
    assert_eq!(in_force(1_000), ("Centrifugal pump".into(), None, 1_000));
    sign("Werkspumpe", vec![], false, 4_000);
    let german = Some("de".to_owned());
    assert_eq!(
        in_force(5_000),
        ("Werkspumpe".into(), german.clone(), 5_000)
    );
    sign("Werkspumpe", vec!["Hauspumpe".into()], false, 6_000);
    sign("Bergpumpe", vec![], true, 7_000);
    assert_eq!(in_force(8_000), ("Werkspumpe".into(), german, 5_000));
    assert_eq!(
        records(&config).iter().map(|r| r.cause).collect::<Vec<_>>(),
        [LabelCause::FirstLoad, LabelCause::SiteDecision]
    );
}

/// A damaged label record is refused, never read past.
#[test]
fn a_damaged_label_record_is_refused() {
    let (_dir, config) = site();
    let mut bytes = kyubi_core::Record::of(&LabelInForce {
        concept: NonZeroU32::new(151).unwrap(),
        language: None,
        text: "Temperature".into(),
        source: LabelSource::Dictionary,
        cause: LabelCause::FirstLoad,
        at_ms: 1,
    })
    .unwrap()
    .to_bytes();
    // The meaning's number follows the kind's code: made 0.
    bytes[1..5].fill(0);
    let damaged = kyubi_core::Record::from_bytes(&bytes).unwrap();
    Writing::definitions(&config).seal(vec![damaged]).unwrap();
    assert!(replay(&config, page()).is_err());
}
