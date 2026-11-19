//! The set-up draft through the real engine: kept across a restart, a stale edit refused,
//! hostile names refused with nothing stored, a review applied only through its own group,
//! and every applied edit sealed in the access log before it is stored.
use super::*;

fn draft(ports: &Ports) -> api::SetupDraftView {
    match ports.look_now(api::LookQuery::SetupDraft {}, budget()).unwrap() {
        api::LookReply::SetupDraft(view) => view,
        other => panic!("{other:?}"),
    }
}

fn name_it(view: api::Digest, name: &str) -> api::SetupChange {
    api::SetupChange {
        resource: api::SetupResource::Draft,
        candidate: api::Artifact {
            id: api::Name::new("setup-draft").unwrap(),
            digest: view,
        },
        edit: Some(api::SetupEdit::SiteName { name: name.into() }),
    }
}

async fn review_setup(
    ports: &Ports,
    who: &api::Caller,
    c: api::SetupChange,
) -> Result<api::Digest, api::Error> {
    match api::SetUp::review(ports, who, c).await? {
        api::ReviewResult::Ready(r) => Ok(r.digest),
        api::ReviewResult::Job(_) => panic!("reviews are immediate"),
    }
}

async fn apply_setup(
    ports: &Ports,
    who: &api::Caller,
    digest: api::Digest,
) -> Result<api::Progress, api::Error> {
    let job = api::SetUp::apply(
        ports,
        who,
        api::Apply {
            digest,
            approvals: vec![],
        },
    )
    .await?;
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match api::Jobs::progress(ports, who, &job).await {
                Ok(api::Progress::Queued) => tokio::time::sleep(Duration::from_millis(10)).await,
                other => return other,
            }
        }
    })
    .await
    .expect("the change did not finish")
}

#[test]
fn a_site_name_is_kept_by_the_engine_across_a_restart_and_the_running_setup_is_untouched() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let running = std::fs::read(&config).unwrap();
    let ports = ports(&config);
    let empty = draft(&ports);
    assert_eq!(empty.draft, api::SetupDraft::default());
    let alice = person("alice");
    run(async {
        let reviewed = review_setup(&ports, &alice, name_it(empty.view, " Cork packaging "))
            .await
            .unwrap();
        // Reviewed is not stored.
        assert_eq!(draft(&ports), empty);
        assert_eq!(
            apply_setup(&ports, &alice, reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    let named = draft(&ports);
    assert_eq!(named.draft.site_name.as_deref(), Some("Cork packaging"));
    assert_eq!(
        named.draft.changed,
        Some(api::DraftChange {
            by: "alice".into(),
            at_ms: AT
        })
    );
    assert_ne!(named.view, empty.view);
    let sealed = closed_access(&config, ports);
    assert!(
        sealed.iter().any(|a| a.person.as_deref() == Some("alice")
            && a.group.as_deref() == Some("set_up")
            && a.phase == "apply"),
        "{sealed:?}"
    );
    // Kyubi restarts: the draft is the same, and nothing touched the running configuration.
    let again = super::ports(&config);
    assert_eq!(draft(&again), named);
    assert_eq!(std::fs::read(&config).unwrap(), running);
}

#[test]
fn two_people_on_one_draft_the_second_is_refused_as_stale_and_nothing_is_lost() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let (alice, bob) = (person("alice"), person("bob"));
    let first = draft(&ports).view;
    run(async {
        let hers = review_setup(&ports, &alice, name_it(first, "Cork packaging"))
            .await
            .unwrap();
        let his = review_setup(&ports, &bob, name_it(first, "Cork plant"))
            .await
            .unwrap();
        apply_setup(&ports, &alice, hers).await.unwrap();
        assert_eq!(
            apply_setup(&ports, &bob, his).await.unwrap(),
            api::Progress::Failed {
                error: api::Error::Conflict
            }
        );
        // His page still shows the old draft: a new edit on it is refused before review.
        assert_eq!(
            review_setup(&ports, &bob, name_it(first, "Cork plant")).await,
            Err(api::Error::Conflict)
        );
        // Someone else's review is not his to apply.
        let hers = review_setup(&ports, &alice, name_it(draft(&ports).view, "Cork 2"))
            .await
            .unwrap();
        assert_eq!(
            apply_setup(&ports, &bob, hers).await,
            Err(api::Error::UnknownReview)
        );
    });
    assert_eq!(
        draft(&ports).draft.site_name.as_deref(),
        Some("Cork packaging")
    );
}

#[test]
fn hostile_names_are_refused_and_nothing_is_stored() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let view = draft(&ports).view;
    let alice = person("alice");
    let long = "x".repeat(ports.screens.cell_bytes.get() + 1);
    run(async {
        for name in ["", "  ", "Cork\r\npackaging", "a\u{1b}[2J", long.as_str()] {
            assert_eq!(
                review_setup(&ports, &alice, name_it(view, name)).await,
                Err(api::Error::InvalidRequest),
                "{name:?}"
            );
        }
        // Nobody: refused before anything is read.
        assert_eq!(
            review_setup(&ports, &api::Caller::anonymous(), name_it(view, "Cork")).await,
            Err(api::Error::Unauthorized)
        );
        // Another resource or no edit at all.
        let mut other = name_it(view, "Cork");
        other.resource = api::SetupResource::Connections;
        assert_eq!(
            review_setup(&ports, &alice, other).await,
            Err(api::Error::NotFound)
        );
        let mut nothing = name_it(view, "Cork");
        nothing.edit = None;
        assert_eq!(
            review_setup(&ports, &alice, nothing).await,
            Err(api::Error::Unsupported)
        );
    });
    assert!(!crate::state::dir(&config).join("setup-draft.json").exists());
    assert_eq!(draft(&ports).view, view);
}

#[test]
fn a_review_is_applied_only_through_the_group_it_was_made_in() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let alice = person("alice");
    let view = draft(&ports).view;
    run(async {
        let reviewed = review_setup(&ports, &alice, name_it(view, "Cork packaging"))
            .await
            .unwrap();
        assert_eq!(
            apply(&ports, &alice, reviewed).await,
            Err(api::Error::UnknownReview)
        );
        // Still there for its own group.
        assert_eq!(
            apply_setup(&ports, &alice, reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
}

#[test]
fn a_draft_file_that_is_not_a_draft_is_reported_unavailable_never_shown_as_empty() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let path = crate::state::dir(&config).join("setup-draft.json");
    std::fs::write(&path, b"{\"site_name\": 7}").unwrap();
    assert_eq!(
        ports.look_now(api::LookQuery::SetupDraft {}, budget()),
        Err(api::Error::Unavailable)
    );
}

fn choices(ports: &Ports) -> api::SetupChoices {
    match ports.look_now(api::LookQuery::SetupChoices {}, budget()).unwrap() {
        api::LookReply::SetupChoices(view) => view,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_schema_step_offers_the_configured_packs_with_their_levels_and_keeps_the_choice() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let offered = choices(&ports);
    let ids: Vec<_> = offered.schemas.iter().map(|s| s.id.as_str()).collect();
    // Every selectable pack of the folder; the abstract ones (common, mapping-format) never.
    assert_eq!(ids, ["isa51", "isa88", "isa95", "isa95-isa88"]);
    let isa95 = offered.schemas.iter().find(|s| s.id == "isa95").unwrap();
    assert_eq!(isa95.levels.len(), 6);
    assert_eq!(isa95.example.split('/').count(), 6);
    assert!(isa95.example.starts_with("gis/pbg/"), "{}", isa95.example);
    assert!(!isa95.in_use);
    assert!(offered.schemas.iter().find(|s| s.id == "isa95-isa88").unwrap().in_use);
    let alice = person("alice");
    run(async {
        let view = draft(&ports).view;
        let mut unknown = name_it(view, "x");
        unknown.edit = Some(api::SetupEdit::Schema { pack: "made-up".into() });
        assert_eq!(review_setup(&ports, &alice, unknown).await, Err(api::Error::NotFound));
        let mut pick = name_it(view, "x");
        pick.edit = Some(api::SetupEdit::Schema { pack: "isa95".into() });
        let reviewed = review_setup(&ports, &alice, pick).await.unwrap();
        apply_setup(&ports, &alice, reviewed).await.unwrap();
    });
    assert_eq!(draft(&ports).draft.schema.as_deref(), Some("isa95"));
}
