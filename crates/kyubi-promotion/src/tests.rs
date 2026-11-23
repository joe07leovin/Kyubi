#![allow(clippy::unwrap_used)]
use super::file::*;
use ring::signature::KeyPair as _;

fn key(id: &str) -> (SigningKey, Trust) {
    let pkcs8 =
        ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
    let pair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let public = pair.public_key().as_ref().to_vec();
    (
        SigningKey {
            id: id.into(),
            pkcs8: pkcs8.as_ref().to_vec(),
        },
        Trust(vec![(id.into(), public)]),
    )
}

fn sealed() -> Sealed {
    Sealed {
        log: "edge-1/definitions".into(),
        record: 42,
        chain: "ab".repeat(32),
    }
}

const RULE: &str = "id: hot-tank\nwhen: temp > 80\nthen: flag\n";
const MAX: usize = 64 * 1024;

fn limits() -> kyubi_strict::Limits {
    kyubi_strict::Limits {
        bytes: MAX,
        ..kyubi_strict::Limits::shipped()
    }
}

#[test]
fn a_written_file_reads_back_exactly_and_shows_its_text_as_lines() {
    let (signing, trust) = key("site-a");
    let text = write(Kind::Rule, "hot-tank", 3, RULE, sealed(), &signing).unwrap();
    assert!(text.contains("canonical: |\n  id: hot-tank\n"), "{text}");
    let back = read(&text, limits(), &trust).unwrap();
    assert_eq!(
        (
            back.kind,
            back.id.as_str(),
            back.version,
            back.canonical.as_str()
        ),
        (Kind::Rule, "hot-tank", 3, RULE)
    );
    assert_eq!(back.sealed, sealed());
    // Text a literal block cannot keep exactly is written escaped and still reads back.
    for awkward in [
        "  leading spaces\n",
        "no newline",
        "tab\there\n",
        "two\n\n",
        "",
    ] {
        let text = write(Kind::Formula, "f", 1, awkward, sealed(), &signing).unwrap();
        assert_eq!(
            read(&text, limits(), &trust).unwrap().canonical,
            awkward,
            "{text}"
        );
    }
}

#[test]
fn an_edited_text_or_hash_or_a_foreign_key_is_refused() {
    let (signing, trust) = key("site-a");
    let text = write(Kind::Rule, "hot-tank", 3, RULE, sealed(), &signing).unwrap();
    let edited = text.replace("temp > 80", "temp > 90");
    assert_eq!(read(&edited, limits(), &trust), Err(Refused::Hash));
    // Text and hash edited together: the signature no longer covers them.
    let rehashed = edited.replace(&hash_of(RULE), &hash_of(&RULE.replace("80", "90")));
    assert_eq!(read(&rehashed, limits(), &trust), Err(Refused::Signature));
    let moved = text.replace("record: 42", "record: 43");
    assert_eq!(read(&moved, limits(), &trust), Err(Refused::Signature));
    let (_, other) = key("site-a");
    assert_eq!(read(&text, limits(), &other), Err(Refused::Signature));
    assert_eq!(
        read(&text, limits(), &Trust(vec![])),
        Err(Refused::Signature)
    );
}

#[test]
fn hostile_files_are_refused_never_a_crash() {
    let (signing, trust) = key("site-a");
    let good = write(Kind::Rule, "hot-tank", 3, RULE, sealed(), &signing).unwrap();
    assert_eq!(
        read(&"x".repeat(MAX + 1), limits(), &trust),
        Err(Refused::TooLarge(MAX))
    );
    let cases = [
        // malformed
        "format: [1\n".to_owned(),
        // anchors and aliases
        good.replacen("kind: rule", "kind: &k rule", 1),
        format!("{good}extra: *k\n"),
        // tags
        good.replacen("kind: rule", "kind: !!str rule", 1),
        good.replacen("version: 3", "version: !custom 3", 1),
        // duplicate and unknown keys
        format!("{good}kind: pack\n"),
        format!("{good}command: rm -rf /\n"),
        // a kind that does not exist
        good.replacen("kind: rule", "kind: shell", 1),
        String::new(),
        "\u{0}\u{1}\u{2}".to_owned(),
    ];
    for case in cases {
        assert!(
            matches!(read(&case, limits(), &trust), Err(Refused::Unreadable(_))),
            "{case:?}"
        );
    }
    for id in [
        "../../etc/passwd",
        "a/b",
        ".hidden",
        "x; DROP TABLE rules",
        "$(reboot)",
        "",
    ] {
        assert_eq!(
            write(Kind::Rule, id, 1, RULE, sealed(), &signing).err(),
            Some(Refused::Id(id.into()))
        );
        let forged = good.replacen("id: \"hot-tank\"", &format!("id: {id:?}"), 1);
        assert!(read(&forged, limits(), &trust).is_err(), "{id}");
    }
    assert_eq!(
        read(
            &good.replacen("format: 1", "format: 2", 1),
            limits(),
            &trust
        ),
        Err(Refused::Format(2))
    );
}

mod export {
    use super::*;
    use crate::export::{Budget, Entry, Stopped, export};

    fn entry(id: &str, text: &str) -> Entry {
        Entry {
            kind: Kind::Rule,
            id: id.into(),
            version: 1,
            canonical: text.into(),
            sealed: sealed(),
        }
    }

    const ROOM: Budget = Budget {
        files: 10,
        bytes: 1 << 20,
    };

    #[test]
    fn definitions_land_at_stable_paths_and_a_second_export_changes_nothing() {
        let (signing, trust) = key("site-a");
        let tree = tempfile::tempdir().unwrap();
        let done = export(
            tree.path(),
            [entry("hot-tank", RULE), entry("cold-tank", RULE)],
            &signing,
            ROOM,
        )
        .unwrap();
        assert_eq!(done.written, ["rule/hot-tank.yaml", "rule/cold-tank.yaml"]);
        let text = std::fs::read_to_string(tree.path().join("rule/hot-tank.yaml")).unwrap();
        assert_eq!(read(&text, limits(), &trust).unwrap().canonical, RULE);
        let again = export(tree.path(), [entry("hot-tank", RULE)], &signing, ROOM).unwrap();
        assert_eq!((again.written.len(), again.unchanged), (0, 1));
    }

    #[test]
    fn a_refused_entry_or_an_export_over_budget_writes_nothing() {
        let (signing, _) = key("site-a");
        let tree = tempfile::tempdir().unwrap();
        let refused = export(
            tree.path(),
            [entry("fine", RULE), entry("../escape", RULE)],
            &signing,
            ROOM,
        );
        assert!(matches!(refused, Err(Stopped::Refused { .. })));
        let over = export(
            tree.path(),
            (0..3).map(|i| entry(&format!("r{i}"), RULE)),
            &signing,
            Budget {
                files: 2,
                bytes: 1 << 20,
            },
        );
        assert!(matches!(over, Err(Stopped::Budget("definitions"))));
        let big = export(
            tree.path(),
            [entry("big", &"x\n".repeat(10_000))],
            &signing,
            Budget {
                files: 10,
                bytes: 1000,
            },
        );
        assert!(matches!(big, Err(Stopped::Budget("bytes"))));
        assert_eq!(std::fs::read_dir(tree.path()).unwrap().count(), 0);
    }

    #[test]
    fn an_unwritable_tree_stops_with_its_path() {
        let (signing, _) = key("site-a");
        let tree = tempfile::tempdir().unwrap();
        // A file where the kind's folder should be.
        std::fs::write(tree.path().join("rule"), b"not a folder").unwrap();
        let stopped = export(tree.path(), [entry("hot-tank", RULE)], &signing, ROOM);
        assert!(matches!(stopped, Err(Stopped::Io { .. })), "{stopped:?}");
    }
}

#[test]
fn the_export_key_is_made_once_kept_and_signs_what_its_public_half_verifies() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("promotion/export-key");
    let made = crate::key::load_or_make(&path).unwrap();
    let again = crate::key::load_or_make(&path).unwrap();
    assert_eq!(
        (made.id.clone(), made.pkcs8.clone()),
        (again.id, again.pkcs8)
    );
    let public = crate::key::public_of(&made.pkcs8).unwrap();
    let text = write(Kind::Rule, "r", 1, RULE, sealed(), &made).unwrap();
    assert!(read(&text, limits(), &Trust(vec![(made.id.clone(), public)])).is_ok());
    std::fs::write(&path, b"not a key").unwrap();
    assert!(crate::key::load_or_make(&path).is_err());
}

mod check {
    use super::*;
    use crate::check::{Budget, Explain, Stopped, check};
    use crate::export::{Budget as Room, Entry, export};

    /// Says a change as the lines that differ; refuses a text with `BROKEN` in it.
    struct Lines;
    impl Explain for Lines {
        fn explain(
            &self,
            _: Kind,
            before: Option<&str>,
            after: &str,
        ) -> Result<Vec<String>, String> {
            if after.contains("BROKEN") {
                return Err("line 1: not a rule".into());
            }
            Ok(match before {
                None => vec!["new".into()],
                Some(b) => after
                    .lines()
                    .filter(|l| !b.lines().any(|x| x == *l))
                    .map(|l| format!("now: {l}"))
                    .collect(),
            })
        }
    }

    fn tree(signing: &SigningKey, rules: &[(&str, u32, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        export(
            dir.path(),
            rules.iter().map(|(id, version, text)| Entry {
                kind: Kind::Rule,
                id: (*id).into(),
                version: *version,
                canonical: (*text).into(),
                sealed: sealed(),
            }),
            signing,
            Room {
                files: 100,
                bytes: 1 << 20,
            },
        )
        .unwrap();
        dir
    }

    const ROOM: Budget = Budget { files: 100 };

    #[test]
    fn new_changed_and_removed_definitions_are_said_in_plain_words() {
        let (signing, trust) = key("site-a");
        let test = tree(
            &signing,
            &[
                ("hot-tank", 2, "when: temp > 90\n"),
                ("new-rule", 1, "when: x\n"),
                ("same", 1, "a\n"),
            ],
        );
        let prod = tree(
            &signing,
            &[
                ("hot-tank", 1, "when: temp > 80\n"),
                ("same", 1, "a\n"),
                ("old", 1, "b\n"),
            ],
        );
        let report = check(test.path(), prod.path(), &trust, limits(), &Lines, ROOM).unwrap();
        assert!(report.passes(), "{report:?}");
        let said: Vec<_> = report
            .changes
            .iter()
            .map(|c| (c.path.as_str(), c.versions, c.words.join("; ")))
            .collect();
        assert_eq!(
            said,
            [
                (
                    "rule/hot-tank.yaml",
                    (Some(2), Some(1)),
                    "now: when: temp > 90".into()
                ),
                ("rule/new-rule.yaml", (Some(1), None), "new".into()),
                (
                    "rule/old.yaml",
                    (None, None),
                    "removed in the environment promoted from".into()
                ),
            ]
        );
    }

    #[test]
    fn a_forged_misplaced_or_unparsable_definition_fails_the_check() {
        let (signing, trust) = key("site-a");
        let (stranger, _) = key("site-z");
        let test = tree(&signing, &[("good", 1, "a\n"), ("broken", 1, "BROKEN\n")]);
        let prod = tempfile::tempdir().unwrap();
        // A file signed by a key this environment does not trust.
        let foreign = tree(&stranger, &[("foreign", 1, "a\n")]);
        std::fs::copy(
            foreign.path().join("rule/foreign.yaml"),
            test.path().join("rule/foreign.yaml"),
        )
        .unwrap();
        // A good file under another definition's name.
        std::fs::copy(
            test.path().join("rule/good.yaml"),
            test.path().join("rule/elsewhere.yaml"),
        )
        .unwrap();
        let report = check(test.path(), prod.path(), &trust, limits(), &Lines, ROOM).unwrap();
        assert!(!report.passes());
        let refused: Vec<_> = report.refused.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(refused, ["rule/elsewhere.yaml", "rule/foreign.yaml"]);
        let broken = report
            .changes
            .iter()
            .find(|c| c.path == "rule/broken.yaml")
            .unwrap();
        assert!(!broken.passes && broken.words[0].starts_with("does not parse"));
    }

    #[test]
    fn a_missing_tree_or_one_over_budget_stops_with_its_cause() {
        let (signing, trust) = key("site-a");
        let prod = tempfile::tempdir().unwrap();
        let gone = prod.path().join("no-such-tree");
        assert!(matches!(
            check(&gone, prod.path(), &trust, limits(), &Lines, ROOM),
            Err(Stopped::Tree(..))
        ));
        let test = tree(
            &signing,
            &[("a", 1, "a\n"), ("b", 1, "b\n"), ("c", 1, "c\n")],
        );
        assert!(matches!(
            check(
                test.path(),
                prod.path(),
                &trust,
                limits(),
                &Lines,
                Budget { files: 2 }
            ),
            Err(Stopped::Budget(_, 2))
        ));
    }
}

#[test]
fn a_trust_list_names_keys_by_their_own_ids_and_refuses_anything_else() {
    let (signing, _) = key("unused");
    let public = crate::key::public_of(&signing.pkcs8).unwrap();
    let id = crate::key::id_of(&public);
    let hex = kyubi_fs::hex::encode(&public);
    let good = format!("keys:\n  - id: {id}\n    public: {hex}\n");
    assert_eq!(
        crate::trust::read(&good, limits()).unwrap().0,
        [(id.clone(), public)]
    );
    for bad in [
        format!("keys:\n  - id: someone-else\n    public: {hex}\n"),
        format!("keys:\n  - id: {id}\n    public: abcd\n"),
        format!("keys:\n  - id: {id}\n    public: {hex}\n    admin: true\n"),
        "keys: &all []\n".to_owned(),
        "keys: [\n".to_owned(),
    ] {
        assert!(crate::trust::read(&bad, limits()).is_err(), "{bad}");
    }
}

mod drift {
    use super::*;
    use crate::drift::{State, drift};
    use crate::export::{Budget, Entry, export};

    fn entry(id: &str, version: u32, text: &str) -> Entry {
        Entry {
            kind: Kind::Rule,
            id: id.into(),
            version,
            canonical: text.into(),
            sealed: sealed(),
        }
    }

    #[test]
    fn each_definition_is_in_step_ahead_behind_or_changed_outside_review() {
        let (signing, trust) = key("site-a");
        let tree = tempfile::tempdir().unwrap();
        export(
            tree.path(),
            [
                entry("same", 1, "a\n"),
                entry("newer-in-tree", 2, "b2\n"),
                entry("only-in-tree", 1, "c\n"),
                entry("edited", 1, "d\n"),
            ],
            &signing,
            Budget {
                files: 10,
                bytes: 1 << 20,
            },
        )
        .unwrap();
        let edited = tree.path().join("rule/edited.yaml");
        let text = std::fs::read_to_string(&edited).unwrap();
        std::fs::write(&edited, text.replace("  d\n", "  e\n")).unwrap();
        let running = [
            entry("same", 1, "a\n"),
            entry("newer-in-tree", 1, "b1\n"),
            entry("only-here", 1, "x\n"),
            entry("edited", 1, "d\n"),
        ];
        let found = drift(Kind::Rule, &running, tree.path(), &trust, limits(), 100).unwrap();
        let states: Vec<_> = found.iter().map(|d| (d.path.as_str(), d.state)).collect();
        assert_eq!(
            states,
            [
                ("rule/same.yaml", State::InStep),
                ("rule/newer-in-tree.yaml", State::Behind),
                ("rule/only-here.yaml", State::Ahead),
                ("rule/edited.yaml", State::ChangedOutsideReview),
                ("rule/only-in-tree.yaml", State::Behind),
            ]
        );
        let decide: Vec<_> = found
            .iter()
            .filter(|d| d.needs_a_decision())
            .map(|d| d.path.as_str())
            .collect();
        assert_eq!(
            decide,
            [
                "rule/newer-in-tree.yaml",
                "rule/edited.yaml",
                "rule/only-in-tree.yaml"
            ]
        );
        assert!(
            found[1]
                .words
                .contains("v2 waits in the tree; v1 runs here")
        );
    }

    #[test]
    fn no_tree_means_everything_is_ahead_and_a_tree_over_budget_stops() {
        let (signing, trust) = key("site-a");
        let empty = tempfile::tempdir().unwrap();
        let found = drift(
            Kind::Rule,
            &[entry("r", 1, "a\n")],
            empty.path(),
            &trust,
            limits(),
            10,
        )
        .unwrap();
        assert_eq!(found[0].state, State::Ahead);
        let tree = tempfile::tempdir().unwrap();
        export(
            tree.path(),
            (0..3).map(|i| entry(&format!("r{i}"), 1, "a\n")),
            &signing,
            Budget {
                files: 10,
                bytes: 1 << 20,
            },
        )
        .unwrap();
        assert!(drift(Kind::Rule, &[], tree.path(), &trust, limits(), 2).is_err());
    }
}
