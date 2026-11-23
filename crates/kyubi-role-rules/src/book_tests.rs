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
    // Two versions compared from the sealed records: plain words, the files line by line.
    let compared = Kept.compare(&config, "hot-tank", 2, 1).unwrap();
    assert_eq!((compared.from, compared.to), (1, 2));
    assert_eq!(compared.changes[0].change, api::DiffChange::Changed);
    assert_eq!(
        compared.changes[0].was.as_deref(),
        Some("temperature is above 80")
    );
    assert_eq!(compared.changes.len(), 1, "unchanged cards are left out");
    let changed: Vec<_> = compared
        .lines
        .iter()
        .filter(|l| l.change != api::DiffChange::Same)
        .map(|l| {
            (
                l.change,
                l.text.contains("85") || l.text.contains("80") || l.text.contains("version"),
            )
        })
        .collect();
    assert!(
        changed.iter().all(|(_, about)| *about),
        "{:?}",
        compared.lines
    );
    assert!(changed.iter().any(|(c, _)| *c == api::DiffChange::Added));
    assert!(changed.iter().any(|(c, _)| *c == api::DiffChange::Removed));
    assert_eq!(
        Kept.compare(&config, "hot-tank", 2, 2),
        Err(api::Error::InvalidRequest)
    );
    assert_eq!(
        Kept.compare(&config, "hot-tank", 1, 9),
        Err(api::Error::NotFound)
    );
    // Going back to the running version is refused, and so is going back without a why.
    let back = |version, why: &str| api::RuleChange::Restore {
        version,
        why: why.into(),
    };
    assert_eq!(
        Kept.check(
            &config,
            "supervisor",
            &change(&paused.view, back(2, "too many alarms"))
        ),
        Err(api::Error::InvalidRequest)
    );
    assert_eq!(
        Kept.check(&config, "supervisor", &change(&paused.view, back(1, "  "))),
        Err(api::Error::InvalidRequest)
    );
    // Going back to v1 is a new version, v3, that waits for approval; v2 keeps running.
    Kept.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "supervisor",
        &change(&paused.view, back(1, "85 misses the early warning")),
        12,
    )
    .unwrap();
    let back_waits = rule(&config);
    assert_eq!(back_waits.version, 2);
    assert_eq!(back_waits.proposed.as_ref().unwrap().version, 3);
    assert_eq!(
        back_waits.versions[0].why.as_deref(),
        Some("Go back to v1: 85 misses the early warning")
    );
    // Only one version waits at a time.
    assert_eq!(
        Kept.check(
            &config,
            "operator",
            &change(&back_waits.view, back(1, "again"))
        ),
        Err(api::Error::InvalidRequest)
    );
    // The person who asked cannot approve it; another person can.
    assert_eq!(
        Kept.record(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "supervisor",
            &change(&back_waits.view, api::RuleChange::Send { version: 3 }),
            13,
        ),
        Err(api::Error::ApprovalRequired)
    );
    Kept.record(
        &kyubi_collector::definitions_log::Writing::definitions(&config),
        "engineer",
        &change(&back_waits.view, api::RuleChange::Send { version: 3 }),
        13,
    )
    .unwrap();
    let restored = rule(&config);
    assert_eq!(restored.version, 3);
    assert_eq!(restored.when[0].text, "temperature is above 80");
    assert_eq!(
        restored
            .versions
            .iter()
            .map(|v| (v.version, v.running))
            .collect::<Vec<_>>(),
        [(3, true), (2, false), (1, false)]
    );
    // Approving it runs it, as any approved version.
    assert_eq!(restored.rule.state, api::RuleState::Running);
    let resumed = restored;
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
        (&*"x".repeat(300), api::Error::InvalidRequest),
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
        api::RuleChange::Restore {
            version: 9,
            why: "an older one".into(),
        },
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
            Err(api::Error::InvalidRequest),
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
            Err(api::Error::InvalidRequest)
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
        Err(api::Error::InvalidRequest)
    );
    assert_eq!(
        Kept.propose(
            &kyubi_collector::definitions_log::Writing::definitions(&config),
            "engineer",
            &"x".repeat(MAX_ASKED_BYTES + 1),
            RULE.as_bytes(),
            4
        ),
        Err(api::Error::InvalidRequest)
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
        Err(api::Error::InvalidRequest)
    );
}
