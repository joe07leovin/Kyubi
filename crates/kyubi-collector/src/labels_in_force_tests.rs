use super::*;
use crate::definitions_log::Writing;
use kyubi_context::dictionary_pack::ConceptGroup;
use kyubi_context_contract::LabelSource;
use kyubi_engine_api as api;
use std::collections::BTreeSet;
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

fn concept(id: u32) -> NonZeroU32 {
    NonZeroU32::new(id).unwrap()
}

fn label(text: &str, source: LabelSource) -> ConceptLabel {
    ConceptLabel {
        concept: concept(151),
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

/// Seal `labels` as a pack change at `now_ms`, then read when each took effect.
fn seal_at(
    in_force: &InForce,
    log: &Writing,
    labels: &[ConceptLabel],
    now_ms: i64,
) -> BTreeMap<Key, i64> {
    in_force
        .seal(
            log,
            page(),
            labels,
            |_| LabelCause::Pack,
            |_| Ok(None),
            now_ms,
        )
        .unwrap();
    in_force.since(page(), labels).unwrap()
}

/// The first load seals the label in force with its load time (the label in force when Kyubi
/// first knew the meaning); a pack update that relabels is dated at its own sealed time, and
/// the earlier label's record stays for the readings before it.
#[test]
fn a_pack_relabel_is_dated_at_its_sealed_time_and_keeps_the_previous_label() {
    let (_dir, config) = site();
    let (log, in_force) = (Writing::definitions(&config), InForce::new(&config));
    let key = (concept(151), None);
    let first = label("Temperature", LabelSource::Dictionary);
    assert_eq!(
        seal_at(&in_force, &log, std::slice::from_ref(&first), 1_000)[&key],
        1_000
    );
    let relabel = label("Air temperature", LabelSource::Dictionary);
    assert_eq!(
        seal_at(&in_force, &log, std::slice::from_ref(&relabel), 5_000)[&key],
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
    assert_eq!(in_force.since(page(), &[relabel]).unwrap()[&key], 5_000);
    assert_eq!(records(&config).len(), 2, "only what changes is sealed");
}

/// A restart (a new process: a new writer and follower of the log) re-uses the sealed records:
/// the same labels seal nothing and keep their times; a label that comes back is a change again.
#[test]
fn a_restart_reuses_the_sealed_records() {
    let (_dir, config) = site();
    let labels = [
        label("Temperatura", LabelSource::Output),
        label("Temperature", LabelSource::Dictionary),
        // Two channels of one measure: one record.
        label("Temperatura", LabelSource::Output),
    ];
    let restart = || (Writing::definitions(&config), InForce::new(&config));
    let (log, in_force) = restart();
    let before = seal_at(&in_force, &log, &labels, 1_000);
    assert_eq!(records(&config).len(), 2);
    let (log, in_force) = restart();
    let after = seal_at(&in_force, &log, &labels, 7_000);
    assert_eq!(after, before);
    assert_eq!(records(&config).len(), 2, "a restart sealed again");
    // A clock that went back never dates a label before the one it follows.
    let (log, in_force) = restart();
    let changed = seal_at(
        &in_force,
        &log,
        &[label("Temperatura do ar", LabelSource::Output)],
        500,
    );
    assert_eq!(changed[&(concept(151), Some("pt".into()))], 1_000);
}

/// A reader never seals or dates a label itself: one whose change is not sealed yet waits.
#[test]
fn a_label_not_sealed_yet_waits_and_is_never_dated_by_its_reader() {
    let (_dir, config) = site();
    let (log, in_force) = (Writing::definitions(&config), InForce::new(&config));
    assert!(
        in_force
            .since(page(), &[label("Temperature", LabelSource::Dictionary)])
            .is_err()
    );
    seal_at(
        &in_force,
        &log,
        &[label("Temperature", LabelSource::Dictionary)],
        1_000,
    );
    let relabel = label("Air temperature", LabelSource::Dictionary);
    assert!(in_force.since(page(), &[relabel]).is_err());
    assert_eq!(records(&config).len(), 1, "a reader sealed a label");
}

/// The site signs a German word for a measure while every output is held (no output prepares,
/// none reads): the collector's change path seals it, dated when the site signed it, even
/// though it saw the change later. An output that opens later with its backlog reads that time.
/// A decision that only adds a synonym, or is refused, never moves the label's time.
#[test]
fn a_decision_while_every_output_is_held_is_sealed_at_the_decisions_time() {
    let (dir, config) = site();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let pack = crate::ontology::test_dictionary();
    let limit = std::num::NonZeroUsize::new(65_536).unwrap();
    let measure = concept(151);
    let (group, alias) = pack.concept_ids.name(measure).unwrap();
    assert_eq!(group, ConceptGroup::SignalProperty);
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
                    id: measure,
                    wording: api::LanguageWording {
                        group: api::LanguageTermGroup::SignalProperty,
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
    let (log, in_force) = (Writing::definitions(&config), InForce::new(&config));
    let german: BTreeSet<_> = [Some("de".to_owned())].into();
    // The collector's change path: what it seals at its start and each change it sees.
    let change = |now_ms: i64| {
        let words =
            crate::site_language::site_words(&cache, &pack, &state, &config, limit).unwrap();
        seal_words(&in_force, &log, &words, &german, &state, now_ms).unwrap();
        words
    };
    // An output's look when it opens: the label it shows and when that took effect.
    let output_reads = |words: &crate::site_language::SiteWords| {
        let label = words
            .labels
            .concept_label(
                &words.dictionary,
                ConceptGroup::SignalProperty,
                &alias,
                Some("de"),
            )
            .unwrap();
        let at = in_force
            .since(page(), std::slice::from_ref(&label))
            .unwrap()[&(measure, label.language.clone())];
        (label.text, at)
    };
    let ours = || {
        records(&config)
            .into_iter()
            .filter(|r| r.concept == measure)
            .map(|r| (r.text, r.cause, r.at_ms))
            .collect::<Vec<_>>()
    };
    // No word of the site yet: the dictionary's own label, in no language.
    change(1_000);
    assert_eq!(
        ours(),
        [("Acceleration".into(), LabelCause::FirstLoad, 1_000)]
    );
    let first_load = records(&config).len();
    // Signed at 4 000 while every output is held; the collector sees it at 9 000.
    sign("Werksbeschleunigung", vec![], false, 4_000);
    change(9_000);
    assert_eq!(
        ours()[1..],
        [(
            "Werksbeschleunigung".into(),
            LabelCause::SiteDecision,
            4_000
        )]
    );
    assert_eq!(records(&config).len(), first_load + 1, "only what changed");
    // The output opens at 12 000 with its backlog: the label took effect at 4 000.
    let words = crate::site_language::site_words(&cache, &pack, &state, &config, limit).unwrap();
    assert_eq!(output_reads(&words), ("Werksbeschleunigung".into(), 4_000));
    sign(
        "Werksbeschleunigung",
        vec!["Hausbeschleunigung".into()],
        false,
        13_000,
    );
    sign("Bergbeschleunigung", vec![], true, 14_000);
    let words = change(15_000);
    assert_eq!(output_reads(&words), ("Werksbeschleunigung".into(), 4_000));
    assert_eq!(records(&config).len(), first_load + 1);
}

/// The labels in force follow the log from where they last read it: a look reads only the
/// records sealed since, whatever the log's length.
#[test]
fn a_look_reads_only_what_was_sealed_since_the_last() {
    let (_dir, config) = site();
    let log = Writing::definitions(&config);
    let many: Vec<_> = (1..=50)
        .map(|id| ConceptLabel {
            concept: concept(id),
            ..label("Temperature", LabelSource::Dictionary)
        })
        .collect();
    InForce::new(&config)
        .seal(
            &log,
            page(),
            &many,
            |_| LabelCause::Pack,
            |_| Ok(None),
            1_000,
        )
        .unwrap();
    let in_force = InForce::new(&config);
    assert_eq!(in_force.held(page()).unwrap().len(), 50);
    assert_eq!(in_force.records_read(), 50);
    for _ in 0..3 {
        in_force.held(page()).unwrap();
    }
    assert_eq!(in_force.records_read(), 50, "a look read the log again");
    let one = ConceptLabel {
        concept: concept(51),
        ..label("Pressure", LabelSource::Dictionary)
    };
    in_force
        .seal(
            &log,
            page(),
            std::slice::from_ref(&one),
            |_| LabelCause::Pack,
            |_| Ok(None),
            2_000,
        )
        .unwrap();
    assert_eq!(in_force.since(page(), &[one]).unwrap().len(), 1);
    assert_eq!(in_force.records_read(), 51);
}

/// A damaged label record is refused, never read past: every look refuses it again.
#[test]
fn a_damaged_label_record_is_refused() {
    let (_dir, config) = site();
    let mut bytes = kyubi_core::Record::of(&LabelInForce {
        concept: concept(151),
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
    let in_force = InForce::new(&config);
    assert!(in_force.held(page()).is_err());
    assert!(in_force.held(page()).is_err(), "a second look read past it");
}

/// The seal of a change fails (its writer fails once): the labels wait, and the output that
/// shows them is held. The next look seals them though nothing changed, and the held output's
/// check passes; a look after that, with nothing changed or waiting, seals nothing.
#[test]
fn a_failed_seal_is_sealed_again_at_the_next_look_and_the_held_output_starts() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let (dir, config) = site();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let pack = crate::ontology::test_dictionary();
    let limit = std::num::NonZeroUsize::new(65_536).unwrap();
    let (_, alias) = pack.concept_ids.name(concept(151)).unwrap();
    let alias = alias.to_owned();
    let fails_once = std::sync::Arc::new(AtomicBool::new(true));
    let failing = fails_once.clone();
    let log = Writing::definitions(&config).appending(std::sync::Arc::new(
        move |config, folder, kind, records| {
            if failing.swap(false, Ordering::SeqCst) {
                return Err(anyhow!("no room left on the disk"));
            }
            crate::definitions_log::seal_at(config, folder, kind, records)
        },
    ));
    let in_force = InForce::new(&config);
    let german: BTreeSet<_> = [Some("de".to_owned())].into();
    let cache = crate::site_language::SiteWordsCache::default();
    let words = crate::site_language::site_words(&cache, &pack, &state, &config, limit).unwrap();
    let shown = words
        .labels
        .concept_label(
            &words.dictionary,
            ConceptGroup::SignalProperty,
            &alias,
            Some("de"),
        )
        .unwrap();
    let key = (shown.concept, shown.language.clone());
    // The held output's own check: when its label took effect, or it waits.
    let output_starts = || {
        in_force
            .since(page(), std::slice::from_ref(&shown))
            .map(|at| at[&key])
    };
    let unsealed = Unsealed::default();
    let seals = AtomicUsize::new(0);
    // One tick of the watch: `changed` when it saw a change of the workspace.
    let tick = |changed: bool, now_ms: i64| {
        unsealed.seal(changed, || {
            seals.fetch_add(1, Ordering::SeqCst);
            seal_words(&in_force, &log, &words, &german, &state, now_ms)
        });
    };
    tick(true, 1_000);
    assert!(
        !fails_once.load(Ordering::SeqCst),
        "the writer was not opened"
    );
    assert!(unsealed.waiting());
    assert!(
        output_starts().is_err(),
        "a label that failed to seal was dated"
    );
    assert!(records(&config).is_empty());
    // The next tick: nothing changed, the seal that failed is sealed.
    tick(false, 2_000);
    assert!(!unsealed.waiting());
    assert_eq!(output_starts().unwrap(), 2_000);
    let sealed = records(&config).len();
    assert!(sealed > 0);
    // Nothing changed and nothing waits: no seal.
    tick(false, 3_000);
    assert_eq!(seals.load(Ordering::SeqCst), 2);
    assert_eq!(records(&config).len(), sealed);
}
