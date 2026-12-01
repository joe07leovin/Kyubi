use super::*;
use kyubi_base::role::RuleBook as _;
use kyubi_core::LogStore as _;
use kyubi_wal::{Sealing, WalWriter};

const RULE: &str = "schema: kyubi.rule/v1\nid: hot-tank\nversion: 1\nabout: Hot tank\nowner: role:operator\nscope:\n  for_each:\n    kind: tank\n    where: this.name == \"TK-201\"\ninputs:\n  temp:\n    of: this\n    measure: temperature\n    unit: Cel\n    quality: good\n    hold_up_to: 10s\nwhen:\n- on_change:\n  - temp\nresult:\n  name: high temperature\n  kind: flag\n  condition: temp > 80\ntests: rules/hot-tank.test.yaml\n";

/// A configuration of the test's own; never the repository's config/ or data/.
fn config(dir: &Path) -> PathBuf {
    let path = dir.join("channels.toml");
    std::fs::write(
        &path,
        format!(
            "[edge]\nid='edge-test'\nstate_dir={:?}\nlog_dir={:?}\n",
            dir.join("state").display().to_string(),
            dir.join("log").display().to_string()
        ),
    )
    .unwrap();
    path
}

fn change(view: &api::Digest, change: api::RuleChange) -> api::RuleChangeRequest {
    api::RuleChangeRequest {
        resource: api::RuleResource::Rule,
        candidate: api::Artifact {
            id: api::Name::new("hot-tank").unwrap(),
            digest: *view,
        },
        change,
    }
}

fn rule(config: &Path) -> api::RuleView {
    Kept.rule(config, "hot-tank").unwrap()
}

#[test]
fn an_asked_rule_waits_is_approved_by_another_person_then_paused_and_restored() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    assert!(Kept.rules(&config, 10).unwrap().items.is_empty());
    let asked = "Flag tank TK-201 above 80 degrees Celsius";
    assert_eq!(
        Kept.propose(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "engineer",
            asked,
            RULE.as_bytes(),
            5
        )
        .unwrap(),
        ("hot-tank".into(), 1)
    );
    let view = rule(&config);
    assert_eq!(view.rule.state, api::RuleState::Draft);
    assert_eq!(
        view.asked.as_ref().map(|a| a.sentence.as_str()),
        Some(asked)
    );
    assert_eq!(view.when[0].text, "temperature is above 80");
    assert_eq!(view.when[0].now, None);
    assert_eq!(view.only_if[0].text, "the equipment name equals \"TK-201\"");
    assert_eq!(view.then[0].text, "raise a flag: high temperature");
    assert!(view.would_have_fired.is_none() && view.git.is_none());

    // The person who asked cannot approve it alone; nothing is written.
    let send = change(&view.view, api::RuleChange::Send { version: 1 });
    assert_eq!(Kept.check(&config, "engineer", &send), Ok(true));
    assert_eq!(
        Kept.record(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "engineer",
            &send,
            6
        ),
        Err(api::Error::ApprovalRequired)
    );
    assert_eq!(rule(&config).view, view.view);

    Kept.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "supervisor",
        &send,
        7,
    )
    .unwrap();
    let running = rule(&config);
    assert_eq!(running.rule.state, api::RuleState::Running);
    assert_eq!(running.approved_by.as_deref(), Some("supervisor"));
    assert_eq!(running.rule.since_ms, Some(7));

    // A change on the view before the approval is stale.
    let stale = change(&view.view, api::RuleChange::Pause {});
    assert_eq!(
        Kept.record(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "supervisor",
            &stale,
            8
        ),
        Err(api::Error::Conflict)
    );

    let higher = RULE.replace("temp > 80", "temp > 85");
    assert_eq!(
        Kept.propose(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "engineer",
            "Flag tank TK-201 above 85",
            higher.as_bytes(),
            9
        )
        .unwrap()
        .1,
        2
    );
    let waiting = rule(&config);
    assert!(waiting.rule.waiting);
    let proposed = waiting.proposed.as_ref().unwrap();
    assert_eq!(proposed.after[0].change, api::DiffChange::Changed);
    assert_eq!(
        proposed.after[0].was.as_deref(),
        Some("temperature is above 80")
    );
    Kept.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "supervisor",
        &change(&waiting.view, api::RuleChange::Send { version: 2 }),
        10,
    )
    .unwrap();

    let two = rule(&config);
    Kept.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "supervisor",
        &change(&two.view, api::RuleChange::Pause {}),
        11,
    )
    .unwrap();
    let paused = rule(&config);
    assert_eq!(paused.rule.state, api::RuleState::Paused);
    // Restoring the running version is refused; an older approved one is not.
    assert_eq!(
        Kept.check(
            &config,
            "supervisor",
            &change(&paused.view, api::RuleChange::Restore { version: 2 })
        ),
        Err(api::Error::Refused(api::Reason::RuleState))
    );
    Kept.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "supervisor",
        &change(&paused.view, api::RuleChange::Restore { version: 1 }),
        12,
    )
    .unwrap();
    let restored = rule(&config);
    assert_eq!(restored.version, 1);
    assert_eq!(restored.rule.state, api::RuleState::Paused);
    assert_eq!(
        restored
            .versions
            .iter()
            .map(|v| (v.version, v.running))
            .collect::<Vec<_>>(),
        [(2, false), (1, true)]
    );
    Kept.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "operator",
        &change(&restored.view, api::RuleChange::Resume {}),
        13,
    )
    .unwrap();
    let resumed = rule(&config);
    Kept.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "operator",
        &change(
            &resumed.view,
            api::RuleChange::Offer {
                sites: vec!["plant-b".into()],
            },
        ),
        14,
    )
    .unwrap();
    let offered = rule(&config);
    assert_eq!(offered.sites[1].site, "plant-b");
    assert_eq!(offered.sites[1].state, "offered");
    assert_eq!(
        Kept.rules(&config, 10).unwrap().items[0].state,
        api::RuleState::Running
    );
}

#[test]
fn hostile_ids_unknown_versions_and_bad_offers_are_refused_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    Kept.propose(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "engineer",
        "Hot tank",
        RULE.as_bytes(),
        1,
    )
    .unwrap();
    let view = rule(&config);
    let head = Book::read(&config).unwrap().view();
    let send = change(&view.view, api::RuleChange::Send { version: 1 });
    Kept.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "supervisor",
        &send,
        2,
    )
    .unwrap();
    let view = rule(&config);
    let head_now = Book::read(&config).unwrap().view();
    assert_ne!(head, head_now);
    for (id, wanted) in [
        ("other", api::Error::NotFound),
        (
            &*"x".repeat(300),
            api::Error::Refused(api::Reason::RuleNameInvalid),
        ),
    ] {
        let mut bad = change(&view.view, api::RuleChange::Pause {});
        bad.candidate.id = api::Name::new(id).unwrap();
        assert_eq!(
            Kept.record(
                &kyubi_collector::definitions_log::Writing::definitions(&config),
                "supervisor",
                &bad,
                3
            ),
            Err(wanted),
            "{id}"
        );
    }
    for refused in [
        api::RuleChange::Send { version: 9 },
        api::RuleChange::Discard { version: 9 },
        api::RuleChange::Restore { version: 9 },
    ] {
        assert_eq!(
            Kept.record(
                &kyubi_collector::definitions_log::Writing::definitions(&config),
                "supervisor",
                &change(&view.view, refused),
                3
            ),
            Err(api::Error::NotFound)
        );
    }
    for sites in [
        vec![],
        vec!["".into()],
        vec![" plant-b".into()],
        vec!["a".into(), "a".into()],
        vec!["x".repeat(4096)],
    ] {
        assert_eq!(
            Kept.record(
                &kyubi_collector::definitions_log::Writing::definitions(&config),
                "supervisor",
                &change(
                    &view.view,
                    api::RuleChange::Offer {
                        sites: sites.clone()
                    }
                ),
                3
            ),
            Err(api::Error::Refused(api::Reason::SitesInvalid)),
            "{sites:?}"
        );
    }
    // A version that is no longer waiting cannot be sent or discarded again.
    for again in [
        api::RuleChange::Send { version: 1 },
        api::RuleChange::Discard { version: 1 },
    ] {
        assert_eq!(
            Kept.record(
                &kyubi_collector::definitions_log::Writing::definitions(&config),
                "operator",
                &change(&view.view, again),
                3
            ),
            Err(api::Error::Refused(api::Reason::RuleState))
        );
    }
    assert_eq!(
        Book::read(&config).unwrap().view(),
        head_now,
        "nothing was written"
    );
    // Not a rule, or a sentence over its limit: nothing kept.
    assert_eq!(
        Kept.propose(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "engineer",
            "x",
            b"id: ../../etc",
            4
        ),
        Err(api::Error::Refused(api::Reason::RuleTextInvalid))
    );
    assert_eq!(
        Kept.propose(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "engineer",
            &"x".repeat(MAX_ASKED_BYTES + 1),
            RULE.as_bytes(),
            4
        ),
        Err(api::Error::Refused(api::Reason::TooLong))
    );
    assert_eq!(Book::read(&config).unwrap().view(), head_now);
}

#[test]
fn the_book_rebuilt_from_the_same_records_is_the_same_and_the_list_stays_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    for n in 0..30 {
        let text = RULE.replace("hot-tank", &format!("hot-tank-{n:02}"));
        Kept.propose(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "engineer",
            "Hot tank",
            text.as_bytes(),
            n,
        )
        .unwrap();
    }
    let first = Kept.rules(&config, 1000).unwrap();
    assert_eq!(first, Kept.rules(&config, 1000).unwrap());
    assert_eq!(first.items.len(), 30);
    assert_eq!(Kept.rules(&config, 7).unwrap().items.len(), 7);
}

/// The definitions log holds the site's other definitions beside the rules (a label coming into
/// force): the book reads past them, and its view moves only with a rule record.
#[test]
fn the_book_reads_past_the_sites_other_definitions() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let log = kyubi_collector::definitions_log::Writing::definitions(&config);
    let label = |at_ms| {
        kyubi_core::Record::of(&kyubi_context::label_record::LabelInForce {
            concept: std::num::NonZeroU32::new(151).unwrap(),
            language: None,
            text: format!("Temperature {at_ms}"),
            source: kyubi_context_contract::LabelSource::Dictionary,
            cause: kyubi_context::label_record::LabelCause::FirstLoad,
            at_ms,
        })
        .unwrap()
    };
    log.seal(vec![label(1)]).unwrap();
    Kept.propose(&log, "engineer", "Hot tank", RULE.as_bytes(), 5)
        .unwrap();
    let view = Kept.rules(&config, 10).unwrap().view;
    log.seal(vec![label(2)]).unwrap();
    let after = Kept.rules(&config, 10).unwrap();
    assert_eq!(after.items.len(), 1);
    assert_eq!(after.view, view, "a label moved the rules' view");
}

/// The book reads past only the definitions the kinds table lists for the definitions log (a
/// label in force); a kind it does not know is refused: a code no table lists, a misnamed kind,
/// a kind of another log.
#[test]
fn the_book_refuses_a_kind_it_does_not_know() {
    struct Misnamed;
    impl kyubi_core::RecordKind for Misnamed {
        const NAMES: &'static [&'static str] = &["LabelsInForce"];
        fn encode_body(&self, enc: &mut kyubi_core::Encoder) {
            enc.u8(1);
        }
        fn decode_body(
            _: &str,
            _: u32,
            dec: &mut kyubi_core::Decoder<'_>,
        ) -> Result<Self, kyubi_core::DecodeError> {
            dec.u8().map(|_| Self)
        }
    }
    let label = Record::of(&kyubi_context::label_record::LabelInForce {
        concept: std::num::NonZeroU32::new(151).unwrap(),
        language: None,
        text: "Temperature".into(),
        source: kyubi_context_contract::LabelSource::Dictionary,
        cause: kyubi_context::label_record::LabelCause::FirstLoad,
        at_ms: 1,
    })
    .unwrap();
    assert!(rule_record(&label).unwrap().is_none());
    let coded = |code: u8| {
        let mut bytes = label.to_bytes();
        bytes[0] = code;
        Record::from_bytes(&bytes).unwrap()
    };
    let names_confirmed = kyubi_core::Kind::of("NamesConfirmed", 1).unwrap().code();
    for unknown in [
        coded(200),
        coded(names_confirmed),
        Record::of(&Misnamed).unwrap(),
    ] {
        assert!(rule_record(&unknown).is_err(), "{}", unknown.kind());
    }
}

#[test]
fn a_record_of_another_kind_never_enters_the_definitions_log() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let (path, wal) = log(&config).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    let foreign = kyubi_core::testing::sealed_chain(&kyubi_core::testing::sample_log(), 1)[0]
        .record()
        .clone();
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let mut writer = WalWriter::<Sealing>::open(wal).await.unwrap();
            let refused = writer.append(vec![foreign]).await.unwrap_err();
            assert!(
                format!("{refused:?}").contains("KindNotInLog"),
                "{refused:?}"
            );
            writer.close().await.unwrap();
        });
    assert!(Kept.rules(&config, 10).unwrap().items.is_empty());
}

#[test]
fn the_book_reads_rules_with_the_sites_own_expression_depth() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    // No site file: the shipped depth.
    let shipped = crate::runtime::Settings::shipped().policy.expression_depth;
    assert_eq!(Book::read(&config).unwrap().limits.depth, shipped);
    // The site's own settings, as the engine runs with them.
    let text = crate::runtime::Settings::shipped().text.replace(
        &format!("expression_depth = {shipped}"),
        "expression_depth = 12",
    );
    assert!(text.contains("expression_depth = 12"));
    std::fs::write(config.with_file_name("rules-runtime.toml"), text).unwrap();
    assert_eq!(Book::read(&config).unwrap().limits.depth, 12);
}

/// A rule sent to run is exported as its running version, with where its definition was sealed;
/// a draft never is.
#[test]
fn the_running_version_is_what_promotion_exports() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let log = kyubi_collector::definitions_log::Writing::definitions(&config);
    Kept.propose(&log, "engineer", "Hot tank", RULE.as_bytes(), 1)
        .unwrap();
    assert!(
        Book::read(&config)
            .unwrap()
            .promotion_entries("edge/definitions")
            .is_empty(),
        "a draft is not exported"
    );
    let view = rule(&config).view;
    Kept.record(
        &log,
        "supervisor",
        &change(&view, api::RuleChange::Send { version: 1 }),
        2,
    )
    .unwrap();
    let entries = Book::read(&config)
        .unwrap()
        .promotion_entries("edge/definitions");
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!((entry.id.as_str(), entry.version), ("hot-tank", 1));
    assert!(entry.canonical.contains("hot-tank"), "{}", entry.canonical);
    assert!(entry.sealed.record > 0);
    assert_eq!(entry.sealed.chain.len(), 64);
}

/// Export to the test tree, check the promotion into prod (which trusts the site's key): it
/// passes; an edited rule file in the test tree, or no trust list in prod, does not.
#[test]
fn a_running_rule_is_exported_and_its_promotion_checked() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let log = kyubi_collector::definitions_log::Writing::definitions(&config);
    Kept.propose(&log, "engineer", "Hot tank", RULE.as_bytes(), 1)
        .unwrap();
    let view = rule(&config).view;
    Kept.record(
        &log,
        "supervisor",
        &change(&view, api::RuleChange::Send { version: 1 }),
        2,
    )
    .unwrap();
    let (test, prod) = (dir.path().join("test-tree"), dir.path().join("prod-tree"));
    std::fs::create_dir_all(&prod).unwrap();
    assert!(
        promote_check(&config, &test, &prod).is_err(),
        "no tree yet, no trust list"
    );
    export(&config, &test).unwrap();
    let key = kyubi_promotion::key::load_or_make(
        &kyubi_collector::state::dir(&config).join("promotion/export-key"),
    )
    .unwrap();
    let public = kyubi_promotion::key::public_of(&key.pkcs8).unwrap();
    std::fs::write(
        prod.join(kyubi_promotion::trust::FILE),
        format!(
            "keys:\n  - id: {}\n    public: {}\n",
            key.id,
            kyubi_fs::hex::encode(&public)
        ),
    )
    .unwrap();
    promote_check(&config, &test, &prod).unwrap();
    // The test tree holds what runs here (with prod's trust list copied in): in step.
    std::fs::copy(
        prod.join(kyubi_promotion::trust::FILE),
        test.join(kyubi_promotion::trust::FILE),
    )
    .unwrap();
    drift(&config, &test).unwrap();
    // Prod's tree lacks the rule: this site is ahead, which needs no decision.
    drift(&config, &prod).unwrap();
    let file = test.join("rule/hot-tank.yaml");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("80", "60")).unwrap();
    assert!(
        promote_check(&config, &test, &prod).is_err(),
        "an edited file"
    );
}

/// Central exports a running rule; a site that trusts central's key receives it as a waiting
/// version (a Decision), the same offer twice is the same Decision, an edited or untrusted file
/// is refused, a full site refuses more, and sending it keeps the site's own binding.
#[test]
fn a_rule_offered_by_central_waits_for_the_site_and_keeps_its_binding() {
    let dir = tempfile::tempdir().unwrap();
    for side in ["central", "site"] {
        std::fs::create_dir_all(dir.path().join(side)).unwrap();
    }
    let central = config(&dir.path().join("central"));
    let log = kyubi_collector::definitions_log::Writing::definitions(&central);
    Kept.propose(&log, "engineer", "Hot tank", RULE.as_bytes(), 1)
        .unwrap();
    let view = rule(&central).view;
    Kept.record(
        &log,
        "supervisor",
        &change(&view, api::RuleChange::Send { version: 1 }),
        2,
    )
    .unwrap();
    let tree = dir.path().join("offers");
    export(&central, &tree).unwrap();
    let file = tree.join("rule/hot-tank.yaml");

    let site = config(&dir.path().join("site"));
    assert!(
        receive(&site, &file, 3).is_err(),
        "no trust list for central"
    );
    let key = kyubi_promotion::key::load_or_make(
        &kyubi_collector::state::dir(&central)
            .join("promotion")
            .join("export-key"),
    )
    .unwrap();
    let public = kyubi_promotion::key::public_of(&key.pkcs8).unwrap();
    let trust = kyubi_collector::state::dir(&site).join("promotion");
    std::fs::create_dir_all(&trust).unwrap();
    std::fs::write(
        trust.join("central-trust.yaml"),
        format!(
            "keys:\n  - id: {}\n    public: {}\n",
            key.id,
            kyubi_fs::hex::encode(&public)
        ),
    )
    .unwrap();

    let edited = dir.path().join("edited.yaml");
    std::fs::write(
        &edited,
        std::fs::read_to_string(&file)
            .unwrap()
            .replacen("hot-tank", "hot-tanq", 1),
    )
    .unwrap();
    assert!(receive(&site, &edited, 3).is_err(), "an edited file");

    let got = receive(&site, &file, 3).unwrap();
    assert_eq!(got, Received::Waiting("hot-tank".into(), 1));
    assert_eq!(
        receive(&site, &file, 4).unwrap(),
        Received::Already("hot-tank".into(), 1),
        "the same offer is the same Decision"
    );
    let book = Book::read(&site).unwrap();
    let entry = &book.rules["hot-tank"];
    assert_eq!(
        entry.running, None,
        "nothing runs before a person here sends it"
    );
    assert!(!entry.bound);

    // Central sends a second version; the site holds one waiting offer and may hold one.
    Kept.propose(&log, "engineer", "Hot tank again", RULE.as_bytes(), 5)
        .unwrap();
    let view = rule(&central).view;
    Kept.record(
        &log,
        "supervisor",
        &change(&view, api::RuleChange::Send { version: 2 }),
        6,
    )
    .unwrap();
    let second = dir.path().join("second");
    export(&central, &second).unwrap();
    let full = receive_within(&site, &second.join("rule/hot-tank.yaml"), 7, 1)
        .unwrap_err()
        .to_string();
    assert!(full.contains("decide some"), "{full}");

    // Sent here: it runs, bound once with this site's own binding.
    let view = rule(&site).view;
    let site_log = kyubi_collector::definitions_log::Writing::definitions(&site);
    Kept.record(
        &site_log,
        "site supervisor",
        &change(&view, api::RuleChange::Send { version: 1 }),
        6,
    )
    .unwrap();
    let book = Book::read(&site).unwrap();
    let entry = &book.rules["hot-tank"];
    assert_eq!(entry.running, Some(1));
    assert!(entry.bound, "the site's binding is sealed here");
}

/// Promotion's bounds come from the rules runtime settings; a site file from before them takes
/// the shipped ones.
#[test]
fn promotion_bounds_are_settings() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    assert_eq!(
        crate::runtime::promotion(&config)
            .waiting_from_central
            .get(),
        100
    );
    let shipped = include_str!("../rules-runtime.toml");
    let start = shipped.find("[promotion]").unwrap();
    let end = start + shipped[start..].find("\n[").unwrap();
    let older = format!("{}{}", &shipped[..start], &shipped[end + 1..]);
    std::fs::write(config.with_file_name("rules-runtime.toml"), older).unwrap();
    assert!(
        crate::runtime::Settings::load(&config)
            .unwrap()
            .promotion
            .is_none()
    );
    assert_eq!(crate::runtime::promotion(&config).files.get(), 10_000);
}

/// Kyubi holds an approved rule until its tags exist (a sealed pause of its own, shown as
/// waiting for them), starts it again on its own once they do (sealed too), and never lifts or
/// overrides a person's pause.
#[test]
fn kyubi_holds_a_rule_for_its_tags_starts_it_once_they_exist_and_leaves_a_persons_pause() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    Kept.propose(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "engineer",
        "Flag PT-205 above 6 bar",
        RULE.as_bytes(),
        1,
    )
    .unwrap();
    let send = change(&rule(&config).view, api::RuleChange::Send { version: 1 });
    Kept.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "supervisor",
        &send,
        2,
    )
    .unwrap();
    // Not running a draft: only an approved rule is held.
    let names = vec!["PT-205".to_owned()];
    assert_eq!(
        Kept.hold(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "hot-tank",
            &names,
            3
        ),
        Ok(true)
    );
    let held = rule(&config);
    assert_eq!(held.rule.state, api::RuleState::Waiting);
    assert_eq!(held.rule.waiting_for, names);
    assert_eq!(held.sites[0].state, "waiting for PT-205");
    // The same hold is not sealed twice.
    assert_eq!(
        Kept.hold(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "hot-tank",
            &names,
            4
        ),
        Ok(false)
    );
    // The tag exists: started on its own, a record of its own.
    assert_eq!(
        Kept.hold(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "hot-tank",
            &[],
            5
        ),
        Ok(true)
    );
    let started = rule(&config);
    assert_eq!(started.rule.state, api::RuleState::Running);
    assert!(started.rule.waiting_for.is_empty());
    assert_eq!(started.rule.since_ms, Some(5));
    assert_eq!(
        Kept.hold(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "hot-tank",
            &[],
            6
        ),
        Ok(false)
    );
    // A person's pause stays theirs: not turned into a hold, not lifted by Kyubi.
    let pause = change(&started.view, api::RuleChange::Pause {});
    Kept.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "supervisor",
        &pause,
        7,
    )
    .unwrap();
    assert_eq!(
        Kept.hold(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "hot-tank",
            &names,
            8
        ),
        Ok(false)
    );
    assert_eq!(
        Kept.hold(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "hot-tank",
            &[],
            9
        ),
        Ok(false)
    );
    assert_eq!(rule(&config).rule.state, api::RuleState::Paused);
    // Hostile names are refused before anything is written.
    assert_eq!(
        Kept.hold(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "hot-tank",
            &["a, b".to_owned()],
            10
        ),
        Err(api::Error::Refused(api::Reason::ValueNotPlain))
    );
}

#[test]
fn a_cross_site_binding_changes_only_after_a_new_local_approval() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let log = kyubi_collector::definitions_log::Writing::definitions(&config);
    let source = include_str!("../tests/fixtures/cross-site-rule.yaml");
    let id = "delivery-deficit";
    Kept.propose(
        &log,
        "engineer",
        "review supply binding",
        source.as_bytes(),
        1,
    )
    .unwrap();
    let view = || Kept.rule(&config, id).unwrap();
    let decide = |who, operation, at| {
        let mut request = change(&view().view, operation);
        request.candidate.id = api::Name::new(id).unwrap();
        Kept.record(&log, who, &request, at)
    };
    assert!(view().rule.cross_site);
    assert_eq!(view().rule.state, api::RuleState::Draft);
    assert_eq!(
        decide("engineer", api::RuleChange::Send { version: 1 }, 2),
        Err(api::Error::ApprovalRequired)
    );
    decide("supervisor", api::RuleChange::Send { version: 1 }, 3).unwrap();
    let first = view();
    assert_eq!(first.approved_by.as_deref(), Some("supervisor"));
    let changed = source.replace("target: maintenance", "target: changed");
    Kept.propose(
        &log,
        "engineer",
        "change ticket target",
        changed.as_bytes(),
        4,
    )
    .unwrap();
    let waiting = view();
    assert_eq!(waiting.version, 1);
    assert_eq!(waiting.file, first.file);
    assert_eq!(waiting.proposed.unwrap().version, 2);
    decide("supervisor", api::RuleChange::Pause {}, 5).unwrap();
    assert_eq!(view().rule.state, api::RuleState::Paused);
    decide("supervisor", api::RuleChange::Send { version: 2 }, 6).unwrap();
    assert_eq!(view().version, 2);
    assert_ne!(view().file, first.file);
}
