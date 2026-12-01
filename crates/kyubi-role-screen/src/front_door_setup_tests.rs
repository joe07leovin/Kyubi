//! The set-up draft through the real engine: kept across a restart, a stale edit refused,
//! hostile names refused with nothing stored, a review applied only through its own group,
//! and every applied edit sealed in the access log before it is stored.
use super::*;

fn draft(ports: &Ports) -> api::SetupDraftView {
    match ports
        .look_now(api::LookQuery::SetupDraft {}, budget())
        .unwrap()
    {
        api::LookReply::SetupDraft(view) => view,
        other => panic!("{other:?}"),
    }
}

fn name_it(view: api::Digest, name: &str) -> api::SetupChange {
    api::SetupChange {
        ask: None,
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
            signature: None,
        },
    )
    .await?;
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match api::Jobs::progress(ports, who, &job).await {
                Ok(api::Progress::Queued | api::Progress::Running { .. }) => {
                    tokio::time::sleep(Duration::from_millis(10)).await
                }
                other => return other,
            }
        }
    })
    .await
    .expect("the change did not finish")
}

/// A finished whole-site Ask job of `who` that proposed only this site name, offered to `ports`.
async fn site_ask(ports: &Ports, config: &Path, who: &api::Caller, name: &str) -> api::JobHandle {
    let asks = ports.site_asks.get().cloned().unwrap_or_else(|| {
        let drafts = Arc::new(crate::ask_drafts::Drafts::new(
            "site-draft",
            config.to_owned(),
            Arc::new(crate::credential_tests::provider()),
            8,
        ));
        ports.offer_site_asks(Arc::new(crate::site_setup_ask::SiteAsks::new(drafts)));
        ports.site_asks.get().cloned().unwrap()
    });
    let plan = serde_json::json!({"name": name, "template": null, "schema": null, "sources": [], "outputs": []});
    let job = asks
        .drafts
        .start(who, "ask".into(), async move {
            Ok((plan.to_string(), "test".into()))
        })
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while asks.drafts.get(who, &job).unwrap().state != api::AskState::Ready {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the ask did not finish");
    job
}

#[test]
fn an_edit_is_marked_from_ask_only_by_the_engines_own_ask_job_and_only_once() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let (alice, bob) = (person("alice"), person("bob"));
    run(async {
        let view = draft(&ports).view;
        // Before any Ask is on, a claimed job is unknown.
        let unknown = api::JobHandle {
            id: api::Name::new("site-draft-1").unwrap(),
        };
        let mut claimed = name_it(view, "Cork packaging");
        claimed.ask = Some(unknown);
        assert_eq!(
            review_setup(&ports, &alice, claimed.clone()).await,
            Err(api::Error::NotFound)
        );
        let job = site_ask(&ports, &config, &alice, "Cork packaging").await;
        // An id the engine never issued, and another person's job: not found.
        claimed.ask = Some(api::JobHandle {
            id: api::Name::new("site-draft-99").unwrap(),
        });
        assert_eq!(
            review_setup(&ports, &alice, claimed).await,
            Err(api::Error::NotFound)
        );
        let mut mine = name_it(view, "Cork packaging");
        mine.ask = Some(job.clone());
        assert_eq!(
            review_setup(&ports, &bob, mine.clone()).await,
            Err(api::Error::NotFound)
        );
        // An edit its plan did not propose, or one that is no choice at all.
        let mut other = name_it(view, "West plant");
        other.ask = Some(job.clone());
        assert_eq!(
            review_setup(&ports, &alice, other).await,
            Err(api::Error::Refused(api::Reason::SetupValueInvalid))
        );
        let mut sign = edit_it(view, api::SetupEdit::Sign {});
        sign.ask = Some(job.clone());
        assert!(review_setup(&ports, &alice, sign).await.is_err());
        assert!(draft(&ports).draft.unchecked_ask.is_empty());
        // The proposed edit is accepted, and the engine marks it for review itself.
        let reviewed = review_setup(&ports, &alice, mine.clone()).await.unwrap();
        assert_eq!(
            apply_setup(&ports, &alice, reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
        let after = draft(&ports);
        assert_eq!(after.draft.site_name.as_deref(), Some("Cork packaging"));
        assert!(
            after
                .draft
                .unchecked_ask
                .contains(&api::AskReviewStep::Name)
        );
        // The same proposal is not applied twice, not even from a review made earlier.
        let mut again = mine.clone();
        again.candidate.digest = after.view;
        assert_eq!(
            review_setup(&ports, &alice, again).await,
            Err(api::Error::Conflict)
        );
        // An edit without an Ask job is never marked.
        let plain = review_setup(&ports, &alice, name_it(after.view, "Cork two"))
            .await
            .unwrap();
        apply_setup(&ports, &alice, plain).await.unwrap();
        assert_eq!(draft(&ports).draft.site_name.as_deref(), Some("Cork two"));
    });
}

#[test]
fn an_ask_edit_that_could_not_be_stored_is_given_back_and_applies_when_tried_again() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let alice = person("alice");
    run(async {
        let job = site_ask(&ports, &config, &alice, "Cork packaging").await;
        let view = draft(&ports).view;
        let mut proposal = name_it(view, "Cork packaging");
        proposal.ask = Some(job);
        let reviewed = review_setup(&ports, &alice, proposal.clone())
            .await
            .unwrap();
        // The draft's place cannot be written: a folder stands where its file belongs.
        let place = kyubi_collector::state::dir(&config).join("setup-draft.json");
        std::fs::create_dir_all(&place).unwrap();
        assert_eq!(
            apply_setup(&ports, &alice, reviewed).await,
            Ok(api::Progress::Failed {
                error: api::Error::Unavailable
            })
        );
        std::fs::remove_dir(&place).unwrap();
        assert_eq!(draft(&ports).draft.site_name, None);
        // The failed apply gave the proposal back: the same edit is accepted and applied.
        let reviewed = review_setup(&ports, &alice, proposal.clone())
            .await
            .unwrap();
        assert_eq!(
            apply_setup(&ports, &alice, reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
        assert_eq!(
            draft(&ports).draft.site_name.as_deref(),
            Some("Cork packaging")
        );
        // Applied now, it is spent again.
        let mut again = proposal;
        again.candidate.digest = draft(&ports).view;
        assert_eq!(
            review_setup(&ports, &alice, again).await,
            Err(api::Error::Conflict)
        );
    });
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
        let mut proposal = name_it(empty.view, " Cork packaging ");
        proposal.ask = Some(site_ask(&ports, &config, &alice, "Cork packaging").await);
        let reviewed = review_setup(&ports, &alice, proposal).await.unwrap();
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
    assert!(
        named
            .draft
            .unchecked_ask
            .contains(&api::AskReviewStep::Name)
    );
    run(async {
        let check = edit_it(
            named.view,
            api::SetupEdit::CheckAskStep {
                step: api::AskReviewStep::Name,
            },
        );
        let reviewed = review_setup(&again, &alice, check).await.unwrap();
        assert_eq!(
            apply_setup(&again, &alice, reviewed).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    // A second restart: the access log is released by the stop, never by a drop alone.
    again.stop();
    drop(again);
    assert!(draft(&super::ports(&config)).draft.unchecked_ask.is_empty());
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
                Err(api::Error::Refused(api::Reason::SetupValueInvalid)),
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
    assert!(
        !kyubi_collector::state::dir(&config)
            .join("setup-draft.json")
            .exists()
    );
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
    let path = kyubi_collector::state::dir(&config).join("setup-draft.json");
    std::fs::write(&path, b"{\"site_name\": 7}").unwrap();
    assert_eq!(
        ports.look_now(api::LookQuery::SetupDraft {}, budget()),
        Err(api::Error::Unavailable)
    );
}

fn choices(ports: &Ports) -> api::SetupChoices {
    match ports
        .look_now(api::LookQuery::SetupChoices {}, budget())
        .unwrap()
    {
        api::LookReply::SetupChoices(view) => view,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_shipped_and_own_templates_are_offered_and_a_template_sets_the_schema_and_stack() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    // The site's own template, beside the configuration, and one that refers to a missing pack.
    let own = config.parent().unwrap().join("templates");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("ours.toml"), "id = \"ours\"\nlabel = \"Our plant\"\ndescription = \"Ours\"\nschema = \"isa95\"\nstack = [\"historian\"]\n").unwrap();
    std::fs::write(
        own.join("broken.toml"),
        "id = \"broken\"\nlabel = \"Broken\"\ndescription = \"x\"\nschema = \"no-such-pack\"\n",
    )
    .unwrap();
    let ports = ports(&config);
    let offered = choices(&ports).templates;
    let ids: Vec<_> = offered.iter().map(|t| t.id.as_str()).collect();
    for id in [
        "water-wastewater",
        "packaging-line",
        "discrete-machining",
        "utilities-energy",
        "buildings-hvac",
        "empty",
        "ours",
    ] {
        assert!(ids.contains(&id), "{id} not offered: {ids:?}");
    }
    assert!(!ids.contains(&"broken"));
    let water = offered.iter().find(|t| t.id == "water-wastewater").unwrap();
    assert!(water.card.as_ref().is_some_and(|c| !c.icon.is_empty()));
    let alice = person("alice");
    run(async {
        // A template with another schema than its own is refused; its own is taken.
        let wrong = api::SetupEdit::Template {
            id: "ours".into(),
            schema: Some("isa51".into()),
        };
        assert_eq!(
            step(&ports, &alice, wrong).await.unwrap_err(),
            api::Error::NotFound
        );
        let take = api::SetupEdit::Template {
            id: "ours".into(),
            schema: Some("isa95".into()),
        };
        step(&ports, &alice, take).await.unwrap();
        let held = draft(&ports).draft;
        assert_eq!(
            (held.template.as_deref(), held.schema.as_deref()),
            (Some("ours"), Some("isa95"))
        );
        // Only the template's own starters.
        let alien = api::SetupEdit::Stack {
            starters: vec!["dashboards".into()],
        };
        assert_eq!(
            step(&ports, &alice, alien).await.unwrap_err(),
            api::Error::NotFound
        );
        step(
            &ports,
            &alice,
            api::SetupEdit::Stack {
                starters: vec!["historian".into()],
            },
        )
        .await
        .unwrap();
        assert_eq!(draft(&ports).draft.stack, vec!["historian".to_owned()]);
    });
}

#[test]
fn a_new_box_with_no_schema_folder_is_offered_the_shipped_packs() {
    // A first run's settings, as the installers write them: no [context] at all.
    let dir = TempDir::new().unwrap();
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid='edge-new'\nstate_dir={:?}\nlog_dir={:?}\n",
            dir.path().join("state").display().to_string(),
            dir.path().join("log").display().to_string()
        ),
    )
    .unwrap();
    let ports = ports(&config);
    let offered = choices(&ports);
    let ids: Vec<_> = offered.schemas.iter().map(|s| s.id.as_str()).collect();
    // The recommended pack first (its own card says so), then the others in folder order.
    assert_eq!(ids, ["isa95", "isa88", "isa95-isa88"]);
    assert!(offered.schemas.iter().all(|s| !s.in_use));
    // The site templates beside the shipped schema folder come with them.
    assert!(!offered.templates.is_empty());
}

#[test]
fn the_schema_step_offers_the_configured_packs_with_their_levels_and_keeps_the_choice() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let offered = choices(&ports);
    let ids: Vec<_> = offered.schemas.iter().map(|s| s.id.as_str()).collect();
    // Every selectable pack of the folder; the abstract ones (common, mapping-format) never,
    // nor a naming pack (ISA-5.1: its card's role says so).
    // The recommended pack first (its own card says so), then the others in folder order.
    assert_eq!(ids, ["isa95", "isa88", "isa95-isa88"]);
    let isa95 = offered.schemas.iter().find(|s| s.id == "isa95").unwrap();
    assert_eq!(isa95.levels.len(), 6);
    assert_eq!(isa95.example.split('/').count(), 6);
    // The line reads as the published topic: the site is the box's own site id, one source.
    let api::LookReply::SchemaPreview(preview) = ports
        .look_now(
            api::LookQuery::SchemaPreview {
                pack: "isa95".into(),
                levels: None,
                site: None,
            },
            budget(),
        )
        .unwrap()
    else {
        panic!("not a schema preview");
    };
    assert_eq!(isa95.example, preview.sample.topic);
    assert!(isa95.example.starts_with("gis/"), "{}", isa95.example);
    assert!(!isa95.in_use);
    assert!(
        offered
            .schemas
            .iter()
            .find(|s| s.id == "isa95-isa88")
            .unwrap()
            .in_use
    );
    let alice = person("alice");
    run(async {
        let view = draft(&ports).view;
        let mut unknown = name_it(view, "x");
        unknown.edit = Some(api::SetupEdit::Schema {
            pack: "made-up".into(),
        });
        assert_eq!(
            review_setup(&ports, &alice, unknown).await,
            Err(api::Error::NotFound)
        );
        let mut pick = name_it(view, "x");
        pick.edit = Some(api::SetupEdit::Schema {
            pack: "isa95".into(),
        });
        let reviewed = review_setup(&ports, &alice, pick).await.unwrap();
        apply_setup(&ports, &alice, reviewed).await.unwrap();
    });
    assert_eq!(draft(&ports).draft.schema.as_deref(), Some("isa95"));
}

#[test]
fn a_company_schema_is_checked_in_plain_words_then_uploaded_chosen_and_offered_as_the_companys() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let shipped = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema/isa88.toml"),
    )
    .unwrap();
    // The company's own pack: a shipped one under its own id, its card naming no category.
    let own = shipped
        .replacen("id = \"isa88\"", "id = \"company-lines\"", 1)
        .replace("category = \"Standards\"", "category = \"\"");
    // Refused in plain words, and nothing kept: not a pack, no id, an id already here.
    for (text, words) in [
        ("levels = [", "not a schema pack: line"),
        ("extends = [\"common\"]", "no id"),
        (shipped.as_str(), "already here"),
    ] {
        let checked = ports.schema_check(text).unwrap();
        assert_eq!(checked.id, None);
        assert!(
            checked.problem.as_deref().unwrap().contains(words),
            "{checked:?}"
        );
    }
    assert_eq!(
        ports.schema_check(&own).unwrap().id.as_deref(),
        Some("company-lines")
    );
    let alice = person("alice");
    run(async {
        let view = draft(&ports).view;
        let mut bad = name_it(view, "x");
        bad.edit = Some(api::SetupEdit::SchemaUpload {
            text: "levels = [".into(),
        });
        assert_eq!(
            review_setup(&ports, &alice, bad).await,
            Err(api::Error::Refused(api::Reason::SetupValueInvalid))
        );
        let mut upload = name_it(view, "x");
        upload.edit = Some(api::SetupEdit::SchemaUpload { text: own.clone() });
        let reviewed = review_setup(&ports, &alice, upload).await.unwrap();
        apply_setup(&ports, &alice, reviewed).await.unwrap();
    });
    assert_eq!(draft(&ports).draft.schema.as_deref(), Some("company-lines"));
    let offered = choices(&ports);
    let company = offered
        .schemas
        .iter()
        .find(|s| s.id == "company-lines")
        .unwrap();
    assert_eq!(company.category, kyubi_schema_choices::COMPANY);
    // Kept in the state folder, where the service may write; a second upload of it is refused.
    assert!(
        kyubi_collector::state::schema_packs_dir(&config)
            .join("company-lines.toml")
            .is_file()
    );
    assert!(
        ports
            .schema_check(&own)
            .unwrap()
            .problem
            .unwrap()
            .contains("already here")
    );
}

/// One installed source package that declares an address and a password reference. Its file is
/// metadata only: a test or browse launches nothing that can answer.
fn install_reader(config: &Path, dir: &Path) {
    install_reader_with(config, dir, None);
}

/// The same, carrying a card file (its picture and tags) when given.
fn install_reader_with(config: &Path, dir: &Path, presentation: Option<&str>) {
    use kyubi_adapter_contract::{adapter::*, connection_setup::*};
    let artifact = dir.join("reader.bin");
    std::fs::write(&artifact, b"metadata fixture, never executed").unwrap();
    let candidate = dir.join("reader-candidate");
    let documents: Vec<(&str, &str)> = presentation
        .map(|text| (crate::presentation::KEY, text))
        .into_iter()
        .collect();
    kyubi_config::packages::qualification::native_candidate_with_data(
        &candidate,
        &artifact,
        |path, sha256, bytes| {
            let field = |id: &str, kind: SetupValueKind, default: Option<&str>| SetupField {
                essential: None,
                draft: None,
                id: id.into(),
                label: id.into(),
                help: String::new(),
                required: id == "host",
                max_bytes: 64.try_into().unwrap(),
                kind,
                default: default.map(Into::into),
                apply: None,
            };
            let setup = SetupAdapter {
                id: "fixture-reader".into(),
                label: "Fixture reader".into(),
                description: "Reads nothing; metadata only".into(),
                device_identity: vec![kyubi_adapter_contract::device_identity::Part {
                    field: "host".into(),
                    kind: kyubi_adapter_contract::device_identity::Kind::NetworkHost,
                    first_before: None,
                }],
                actions: vec![],
                fields: vec![
                    field("host", SetupValueKind::Text, Some("127.0.0.1")),
                    field("password", SetupValueKind::Reference, None),
                ],
            };
            let mut manifest = AdapterManifest::native(
                setup,
                PackageFile {
                    path,
                    sha256,
                    bytes,
                },
                "1.0.0",
                "source-v3",
                ResourceKind::Signals,
            )
            .unwrap();
            manifest.protocols = vec!["fixture".into()];
            manifest.capabilities = vec![
                ReadCapability::Read,
                ReadCapability::Browse,
                ReadCapability::Setup,
            ];
            manifest.performance = Some(
                serde_json::from_str(include_str!("../../../testdata/source-rating.json")).unwrap(),
            );
            Ok(manifest)
        },
        &documents,
    )
    .unwrap();
    kyubi_config::packages::qualification::install_candidate(
        &kyubi_collector::state::dir(config),
        &candidate,
    )
    .unwrap();
}

#[test]
fn a_package_shows_its_own_picture_and_tags_and_an_unsafe_one_shows_none() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    install_reader_with(
        &config,
        dir.path(),
        Some(
            "direction = \"in\"\nicon = [\"M3 3.5h10v9H3z\"]\ntags = [\"Poll\"]\ngroup = \"Plant systems\"\n",
        ),
    );
    let door = ports(&config);
    let reader = choices(&door)
        .adapters
        .into_iter()
        .find(|a| a.id == "fixture-reader")
        .unwrap();
    assert_eq!(
        reader.presentation,
        Some(api::Presentation {
            icon: vec!["M3 3.5h10v9H3z".into()],
            tags: vec!["Poll".into()],
            group: Some("Plant systems".into()),
        })
    );

    // A package whose picture carries markup is still offered, without a picture.
    let other = TempDir::new().unwrap();
    let config = config_in(other.path());
    install_reader_with(
        &config,
        other.path(),
        Some("direction = \"in\"\nicon = [\"M0 0\\\"/><script>alert(1)</script>\"]\n"),
    );
    let door = ports(&config);
    let reader = choices(&door)
        .adapters
        .into_iter()
        .find(|a| a.id == "fixture-reader")
        .unwrap();
    assert_eq!(reader.presentation, None);
    assert_eq!(reader.setup.label, "Fixture reader");
}

fn edit_it(view: api::Digest, edit: api::SetupEdit) -> api::SetupChange {
    let mut change = name_it(view, "x");
    change.edit = Some(edit);
    change
}

async fn step(
    ports: &Ports,
    who: &api::Caller,
    edit: api::SetupEdit,
) -> Result<api::Progress, api::Error> {
    let reviewed = review_setup(ports, who, edit_it(draft(ports).view, edit)).await?;
    apply_setup(ports, who, reviewed).await
}

#[test]
fn a_source_is_added_from_the_package_fields_and_its_secret_goes_only_to_the_store() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    install_reader(&config, dir.path());
    let ports = ports(&config);
    let offered = choices(&ports);
    let reader = offered
        .adapters
        .iter()
        .find(|a| a.id == "fixture-reader")
        .unwrap();
    assert_eq!(reader.direction, api::Direction::In);
    assert_eq!(reader.setup.fields.len(), 2);
    assert_eq!(offered.collector.as_deref(), Some("edge-test"));
    let alice = person("alice");
    let add = api::SetupEdit::Add {
        direction: api::Direction::In,
        id: "press-1".into(),
        adapter: "fixture-reader".into(),
        version: "1.0.0".into(),
    };
    let secret = |field: &str, value: Option<&str>| api::SetupEdit::Secret {
        id: "press-1".into(),
        field: field.into(),
        value: value.map(|v| api::SecretText(v.into())),
    };
    run(async {
        assert_eq!(
            step(&ports, &alice, add).await.unwrap(),
            api::Progress::Complete { result: None }
        );
        // A secret typed into a field the package does not declare secret: refused, nothing kept.
        assert_eq!(
            step(&ports, &alice, secret("host", Some("Hunter2-secret"))).await,
            Err(api::Error::Refused(api::Reason::SetupValueInvalid))
        );
        assert_eq!(
            step(&ports, &alice, secret("password", Some("Hunter2-secret")))
                .await
                .unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    let kept = draft(&ports).draft;
    assert_eq!(kept.sources[0].values["host"], "127.0.0.1");
    assert_eq!(
        kept.sources[0].values["password"],
        "kyubi:press_1__password"
    );
    assert_eq!(kept.sources[0].secrets["password"].by, "alice");
    // The value is in the store, readable only through the credential port...
    let resolver = kyubi_base::secrets::resolver(&config);
    assert_eq!(
        resolver
            .resolve("kyubi:press_1__password", 64.try_into().unwrap())
            .unwrap()
            .expose(),
        "Hunter2-secret"
    );
    // ...and nowhere else in the state folder: not the draft or the review drafts (the sealed
    // logs are read through their reader once the engine has closed them, below).
    let (seen, logs) = files_holding(&kyubi_collector::state::dir(&config), b"Hunter2-secret");
    assert!(seen.is_empty(), "{seen:?}");
    assert!(
        !logs.is_empty(),
        "the state folder holds no sealed log to check"
    );
    run(async {
        // Changed, then the source removed: its secret leaves the store with it.
        step(&ports, &alice, secret("password", Some("Second-secret")))
            .await
            .unwrap();
        assert_eq!(
            resolver
                .resolve("kyubi:press_1__password", 64.try_into().unwrap())
                .unwrap()
                .expose(),
            "Second-secret"
        );
        step(
            &ports,
            &alice,
            api::SetupEdit::Remove {
                id: "press-1".into(),
            },
        )
        .await
        .unwrap();
    });
    assert!(
        resolver
            .resolve("kyubi:press_1__password", 64.try_into().unwrap())
            .is_err()
    );
    assert!(draft(&ports).draft.sources.is_empty());
    // Nor in any sealed log: every sealed record's bytes, read through the log's own reader once
    // the engine that writes them has closed (its open segment is locked while it runs).
    ports.stop();
    drop(ports);
    for log in logs {
        let records = sealed_records(&log);
        assert!(
            !records.is_empty(),
            "no sealed record was read from {}",
            log.display()
        );
        for secret in [b"Hunter2-secret".as_slice(), b"Second-secret".as_slice()] {
            assert!(
                !records
                    .iter()
                    .any(|r| r.windows(secret.len()).any(|w| w == secret)),
                "a secret is in the sealed log {}",
                log.display()
            );
        }
    }
}

#[test]
fn a_test_or_browse_that_cannot_reach_the_device_says_why_and_changes_nothing_else() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    install_reader(&config, dir.path());
    let ports = ports(&config);
    let running = std::fs::read(&config).unwrap();
    let alice = person("alice");
    run(async {
        step(
            &ports,
            &alice,
            api::SetupEdit::Add {
                direction: api::Direction::In,
                id: "press-1".into(),
                adapter: "fixture-reader".into(),
                version: "1.0.0".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            step(
                &ports,
                &alice,
                api::SetupEdit::Test {
                    id: "press-1".into()
                }
            )
            .await
            .unwrap(),
            api::Progress::Complete { result: None }
        );
        let tested = draft(&ports).draft.sources[0].test.clone().unwrap();
        assert!(!tested.ok);
        assert!(
            tested
                .cause
                .as_deref()
                .is_some_and(|c| c.contains("Browse and choose the points")),
            "{tested:?}"
        );
        step(
            &ports,
            &alice,
            api::SetupEdit::Browse {
                id: "press-1".into(),
            },
        )
        .await
        .unwrap();
        let browsed = draft(&ports).draft.sources[0].clone();
        assert!(browsed.found.is_empty());
        let cause = browsed.test.and_then(|t| t.cause).unwrap_or_default();
        assert!(!cause.is_empty() && !cause.contains('\n'), "{cause}");
        // Browsed from the draft's own settings, before anything is applied: never looked up
        // among the applied sources.
        assert!(!cause.contains("Unknown installed source"), "{cause}");
    });
    assert_eq!(std::fs::read(&config).unwrap(), running);
}

#[test]
fn a_value_the_package_refuses_is_named_at_its_field_and_the_package_is_not_started() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    install_reader(&config, dir.path());
    let ports = ports(&config);
    let alice = person("alice");
    run(async {
        step(
            &ports,
            &alice,
            api::SetupEdit::Add {
                direction: api::Direction::In,
                id: "press-1".into(),
                adapter: "fixture-reader".into(),
                version: "1.0.0".into(),
            },
        )
        .await
        .unwrap();
    });
    // The address a person must give, still empty when they press Connect (a typed value is
    // checked as it is typed; an empty required field is only found here).
    let mut empty = draft(&ports).draft;
    empty.sources[0].values.insert("host".into(), String::new());
    std::fs::write(
        kyubi_collector::state::dir(&config).join("setup-draft.json"),
        serde_json::to_vec(&empty).unwrap(),
    )
    .unwrap();
    run(async {
        step(
            &ports,
            &alice,
            api::SetupEdit::Test {
                id: "press-1".into(),
            },
        )
        .await
        .unwrap();
        let tested = draft(&ports).draft.sources[0].test.clone().unwrap();
        assert!(!tested.ok);
        assert_eq!(tested.field.as_deref(), Some("host"), "{tested:?}");
        // In the package's own words for the field; the package was never asked (its own
        // answer would be about choosing points).
        let cause = tested.cause.unwrap_or_default();
        assert!(cause.starts_with("host: A value is required"), "{cause}");
        // The screens receive each field settled as shown first or under Advanced.
        let choices = ports.setup_choices(budget()).unwrap();
        let reader = choices
            .adapters
            .iter()
            .find(|a| a.id == "fixture-reader")
            .unwrap();
        let shown: Vec<_> = reader
            .setup
            .fields
            .iter()
            .map(|f| (f.id.as_str(), f.essential))
            .collect();
        // host: required, but it has a default; password: optional.
        assert_eq!(shown, [("host", Some(false)), ("password", Some(false))]);
    });
    // Never set (rather than cleared): the package takes the field's default, and so does the
    // check; it is not refused at that field.
    let mut unset = draft(&ports).draft;
    unset.sources[0].values.remove("host");
    std::fs::write(
        kyubi_collector::state::dir(&config).join("setup-draft.json"),
        serde_json::to_vec(&unset).unwrap(),
    )
    .unwrap();
    run(async {
        step(
            &ports,
            &alice,
            api::SetupEdit::Test {
                id: "press-1".into(),
            },
        )
        .await
        .unwrap();
        let tested = draft(&ports).draft.sources[0].test.clone().unwrap();
        assert_ne!(tested.field.as_deref(), Some("host"), "{tested:?}");
    });
}

/// The plain files under `state` that hold `needle`, read as bytes, and the sealed logs there
/// (folders with a MANIFEST), which are left to their own reader: their writer holds the open
/// segment while it runs, and Windows will not let another reader read past that lock.
fn files_holding(state: &Path, needle: &[u8]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let files = walkdir(state);
    let logs: Vec<PathBuf> = files
        .iter()
        .filter(|f| {
            f.file_name()
                .is_some_and(|n| n == kyubi_wal::names::MANIFEST_FILE)
        })
        .filter_map(|f| f.parent().map(Path::to_path_buf))
        .collect();
    let seen = files
        .into_iter()
        .filter(|f| !logs.iter().any(|log| f.starts_with(log)))
        .filter(|f| {
            std::fs::read(f)
                .unwrap()
                .windows(needle.len())
                .any(|w| w == needle)
        })
        .collect();
    (seen, logs)
}

/// Every sealed record of a closed log, as its bytes, through the log's own reader. The writer
/// seals its last records as it closes, so they are read once they appear.
fn sealed_records(log: &Path) -> Vec<Vec<u8>> {
    let started = std::time::Instant::now();
    loop {
        let records: Vec<Vec<u8>> =
            kyubi_collector::log_view::open(log, &kyubi_core::KindOwners::default())
                .unwrap()
                .rows_since_blocking(None, kyubi_core::Limit::new(10_000).unwrap())
                .unwrap()
                .iter()
                .map(|r| r.to_bytes())
                .collect();
        if !records.is_empty() || started.elapsed() > std::time::Duration::from_secs(10) {
            return records;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn walkdir(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walkdir(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[test]
fn signing_is_refused_until_every_part_is_there_and_a_failed_apply_is_kept_with_its_cause() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    install_reader(&config, dir.path());
    let ports = ports(&config);
    let running = std::fs::read(&config).unwrap();
    let alice = person("alice");
    run(async {
        // Nothing named, no schema, no source: refused before any review.
        assert_eq!(
            step(&ports, &alice, api::SetupEdit::Sign {}).await,
            Err(api::Error::Refused(api::Reason::SetupNotReady))
        );
        step(
            &ports,
            &alice,
            api::SetupEdit::SiteName {
                name: "Cork packaging".into(),
            },
        )
        .await
        .unwrap();
        step(
            &ports,
            &alice,
            api::SetupEdit::Schema {
                pack: "isa95".into(),
            },
        )
        .await
        .unwrap();
        step(
            &ports,
            &alice,
            api::SetupEdit::Add {
                direction: api::Direction::In,
                id: "press-1".into(),
                adapter: "fixture-reader".into(),
                version: "1.0.0".into(),
            },
        )
        .await
        .unwrap();
        // The source never answered its test: still refused.
        assert_eq!(
            step(&ports, &alice, api::SetupEdit::Sign {}).await,
            Err(api::Error::Refused(api::Reason::SetupNotReady))
        );
    });
    let kept = draft(&ports).draft;
    assert!(kept.signed.is_none());
    assert_eq!(kept.parts["name"].by, "alice");
    assert_eq!(kept.parts["sources"].by, "alice");
    // A forged passing test cannot be signed into the running setup: the apply tests again.
    let mut forged = kept.clone();
    forged.sources[0].test = Some(api::DraftTest {
        at_ms: AT,
        ok: true,
        cause: None,
        field: None,
        settings: api::Digest(kyubi_core::Hash32::from_bytes([0; 32])),
        preview: vec![],
    });
    std::fs::write(
        kyubi_collector::state::dir(&config).join("setup-draft.json"),
        serde_json::to_vec(&forged).unwrap(),
    )
    .unwrap();
    run(async {
        assert_eq!(
            step(&ports, &alice, api::SetupEdit::Sign {}).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    let signed = draft(&ports).draft.signed.unwrap();
    assert_eq!(signed.by, "alice");
    assert!(!signed.ok);
    assert!(signed.cause.is_some_and(|c| !c.is_empty()));
    assert_eq!(std::fs::read(&config).unwrap(), running);
}

#[test]
fn opening_a_source_that_is_not_configured_is_refused_and_nothing_is_stored() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    install_reader(&config, dir.path());
    let ports = ports(&config);
    let before = draft(&ports);
    run(async {
        assert_eq!(
            step(
                &ports,
                &person("alice"),
                api::SetupEdit::Open {
                    id: "press-9".into()
                }
            )
            .await,
            Err(api::Error::NotFound)
        );
    });
    assert_eq!(draft(&ports).view, before.view);
}

#[test]
fn the_name_given_in_a_signed_set_up_names_the_site_and_an_unsigned_one_does_not() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let write = |draft: &api::SetupDraft| {
        std::fs::write(
            kyubi_collector::state::dir(&config).join("setup-draft.json"),
            serde_json::to_vec(draft).unwrap(),
        )
        .unwrap();
    };
    let mut named = draft(&ports).draft;
    named.site_name = Some("Cork packaging".into());
    write(&named);
    // Named, not signed: the site is not named yet.
    assert_eq!(ports.site_named(), None);
    let sign = |ok| api::DraftSign {
        by: "alice".into(),
        at_ms: AT,
        ok,
        cause: None,
    };
    named.signed = Some(sign(false));
    write(&named);
    assert_eq!(
        ports.site_named(),
        None,
        "a sign that was not applied names nothing"
    );
    named.signed = Some(sign(true));
    write(&named);
    assert_eq!(
        ports.site_named().map(|s| s.label),
        Some("Cork packaging".to_owned())
    );
}

/// A source configured and running (its connection in the configuration), and a draft that was
/// signed with it: what the set-up looks like after a first sign.
fn signed_with_a_running_source(dir: &Path) -> PathBuf {
    use kyubi_adapter_contract::installed_sources::InstalledConnection;
    let config = config_in(dir);
    let running = InstalledConnection {
        resource: Default::default(),
        id: "press-1".into(),
        adapter: "reader".into(),
        version: "1.0.0".into(),
        digest: "00".repeat(32),
        runtime: None,
        enabled: true,
        settings: kyubi_adapter_contract::connection_setup::SetupDraft {
            adapter: "reader".into(),
            values: BTreeMap::from([("host".to_owned(), "10.0.0.2".to_owned())]),
        },
        channels: vec![],
        policy: toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap(),
    };
    #[derive(serde::Serialize)]
    struct Sources {
        source: Vec<InstalledConnection>,
    }
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push('\n');
    text.push_str(
        &toml::to_string(&Sources {
            source: vec![running],
        })
        .unwrap(),
    );
    std::fs::write(&config, text).unwrap();
    let draft = api::SetupDraft {
        site_name: Some("Cork packaging".into()),
        sources: vec![api::DraftConnection {
            replaces: false,
            id: "press-1".into(),
            adapter: "reader".into(),
            version: "1.0.0".into(),
            values: BTreeMap::from([("host".to_owned(), "10.0.0.1".to_owned())]),
            secrets: BTreeMap::new(),
            points: vec![],
            found: vec![],
            test: None,
            certificates: BTreeMap::new(),
        }],
        changed: Some(api::DraftChange {
            by: "alice".into(),
            at_ms: AT - 10,
        }),
        signed: Some(api::DraftSign {
            by: "alice".into(),
            at_ms: AT - 5,
            ok: true,
            cause: None,
        }),
        ..Default::default()
    };
    let state = kyubi_collector::state::dir(&config);
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("setup-draft.json"),
        serde_json::to_vec(&draft).unwrap(),
    )
    .unwrap();
    config
}

/// The set-up "open" of a source a signed draft holds succeeds, with that source reading at a
/// high rate the whole time: the review covers the draft and the configuration, never live
/// readings. (It was refused every time: the signed draft still held the source.)
#[test]
fn opening_a_signed_source_succeeds_while_it_streams() {
    let dir = TempDir::new().unwrap();
    let config = signed_with_a_running_source(dir.path());
    let ports = ports(&config);
    let streaming = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let writer = {
        let (config, streaming) = (config.clone(), streaming.clone());
        std::thread::spawn(move || {
            let mut n = 0u16;
            while streaming.load(std::sync::atomic::Ordering::Relaxed) {
                n = n.wrapping_add(1);
                run(seal(&config, vec![reading(0, n, None)]));
                std::thread::sleep(Duration::from_millis(30));
            }
        })
    };
    let who = person("alice");
    run(async {
        let reviewed = review_setup(
            &ports,
            &who,
            edit_it(
                draft(&ports).view,
                api::SetupEdit::Open {
                    id: "press-1".into(),
                },
            ),
        )
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(matches!(
            apply_setup(&ports, &who, reviewed).await,
            Ok(api::Progress::Complete { .. })
        ));
    });
    streaming.store(false, std::sync::atomic::Ordering::Relaxed);
    writer.join().unwrap();
    let opened = draft(&ports).draft;
    assert_eq!(opened.sources.len(), 1);
    assert_eq!(
        opened.sources[0].values["host"], "10.0.0.2",
        "what runs now"
    );
    assert!(opened.sources[0].replaces);
}

/// A real change between review and apply is still refused: the draft the open was reviewed on
/// is not the draft any more.
#[test]
fn a_draft_changed_between_review_and_apply_refuses_the_open() {
    let dir = TempDir::new().unwrap();
    let config = signed_with_a_running_source(dir.path());
    let ports = ports(&config);
    let (alice, bob) = (person("alice"), person("bob"));
    run(async {
        let open = review_setup(
            &ports,
            &alice,
            edit_it(
                draft(&ports).view,
                api::SetupEdit::Open {
                    id: "press-1".into(),
                },
            ),
        )
        .await
        .unwrap();
        let rename = review_setup(&ports, &bob, name_it(draft(&ports).view, "Cork line 2"))
            .await
            .unwrap();
        assert!(matches!(
            apply_setup(&ports, &bob, rename).await,
            Ok(api::Progress::Complete { .. })
        ));
        let refused = apply_setup(&ports, &alice, open).await;
        assert!(
            matches!(
                refused,
                Err(api::Error::Conflict) | Ok(api::Progress::Failed { .. })
            ),
            "{refused:?}"
        );
    });
    let after = draft(&ports).draft;
    assert_eq!(
        after.sources[0].values["host"], "10.0.0.1",
        "the open was not applied"
    );
}

/// A fresh site (no packs configured) signs a set-up that chose the isa95 schema from a
/// template: the schema, the template's naming and dictionary are stored as a reviewed
/// revision from the packs shipped beside the program, and Site › Tags then offers the
/// schema's levels (it offered only "Ignore": the choice never reached the configuration).
#[test]
fn a_signed_schema_choice_reaches_the_site_tags_levels_on_a_fresh_site() {
    let dir = TempDir::new().unwrap();
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid='edge-test'\nstate_dir={:?}\nlog_dir={:?}\n",
            dir.path().join("state").display().to_string(),
            dir.path().join("log").display().to_string()
        ),
    )
    .unwrap();
    let before = kyubi_collector::workspace::load(&config).unwrap();
    assert!(
        before
            .context
            .mapping_schema()
            .unwrap()
            .edit_fields()
            .is_empty()
    );
    let ports = ports(&config);
    let chosen = api::SetupDraft {
        schema: Some("isa95".into()),
        template: Some("water-wastewater".into()),
        ..Default::default()
    };
    ports.apply_schema(&chosen, "alice").unwrap();
    let after = kyubi_collector::workspace::load(&config).unwrap();
    let schema = after.context.mapping_schema().unwrap();
    for level in ["site", "area", "equipment", "signal"] {
        assert!(schema.edit_fields().iter().any(|f| f == level), "{level}");
    }
    assert!(!schema.namer().data().fields.is_empty(), "naming pack");
    assert!(
        after
            .ontology
            .as_ref()
            .is_some_and(|d| !d.ontology.units().is_empty())
    );
    // Signing the same choice again stores nothing new.
    let head = kyubi_collector::workspace::collection_head(
        &config,
        &kyubi_collector::state::store(&config),
    )
    .unwrap();
    ports.apply_schema(&chosen, "alice").unwrap();
    assert_eq!(
        kyubi_collector::workspace::collection_head(
            &config,
            &kyubi_collector::state::store(&config)
        )
        .unwrap(),
        head
    );
}

/// Only a schema card chosen, no template (the cloud walk's ISA-95 card): the naming and
/// dictionary packs every isa95 template starts with are stored with it, so names get proposals.
#[test]
fn a_schema_chosen_without_a_template_gets_the_packs_its_templates_agree_on() {
    let dir = TempDir::new().unwrap();
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid='edge-test'\nstate_dir={:?}\nlog_dir={:?}\n",
            dir.path().join("state").display().to_string(),
            dir.path().join("log").display().to_string()
        ),
    )
    .unwrap();
    let ports = ports(&config);
    let chosen = api::SetupDraft {
        schema: Some("isa95".into()),
        site_name: Some("Example Plant".into()),
        ..Default::default()
    };
    ports.apply_schema(&chosen, "alice").unwrap();
    let after = kyubi_collector::workspace::load(&config).unwrap();
    let schema = after.context.mapping_schema().unwrap();
    assert!(schema.edit_fields().iter().any(|f| f == "area"));
    // The site's name is where every new tag starts (the pack's site field).
    assert_eq!(
        after.context.defaults().get("site").map(String::as_str),
        Some("Example Plant")
    );
    assert!(!schema.namer().data().fields.is_empty(), "naming pack");
    assert!(
        after
            .ontology
            .as_ref()
            .is_some_and(|d| !d.ontology.units().is_empty())
    );
}

#[test]
fn an_outputs_contract_is_shown_with_its_map_and_a_line_changes_it_through_review_and_apply() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    // A signed set-up with one output (EXAMPLE) and its signed contract.
    let mut signed = draft(&ports).draft;
    signed.site_name = Some("Example site".into());
    signed.outputs = vec![
        serde_json::from_value(serde_json::json!({
            "id": "example-db", "adapter": "example-postgres", "version": "1.0.0",
            "values": {}, "secrets": {}, "points": [], "found": [], "test": null, "replaces": false
        }))
        .unwrap(),
    ];
    std::fs::write(
        kyubi_collector::state::dir(&config).join("setup-draft.json"),
        serde_json::to_vec(&signed).unwrap(),
    )
    .unwrap();
    let central = kyubi_output_mapping::Central::shipped().unwrap();
    let (library, _) = kyubi_collector::output_contracts::library().unwrap();
    let schema = library.get("sql-context").unwrap();
    let mut contract =
        kyubi_output_mapping::Contract::propose("example-db", schema, &central, None);
    contract.version = 1;
    let folder = kyubi_collector::output_contracts::folder(&config);
    std::fs::create_dir_all(&folder).unwrap();
    kyubi_fs::save(
        &folder.join("example-db.json"),
        &serde_json::to_vec(&contract).unwrap(),
    )
    .unwrap();
    let view = |ports: &Ports| match ports
        .look_now(api::LookQuery::OutputContracts {}, budget())
        .unwrap()
    {
        api::LookReply::OutputContracts(v) => v,
        other => panic!("{other:?}"),
    };
    let shown = view(&ports);
    let one = &shown.outputs[0];
    assert_eq!(one.output, "example-db");
    assert_eq!(one.contract.as_ref().unwrap().cite, "example-db@1");
    assert!(
        !one.parts.is_empty() && !one.fields.is_empty(),
        "both sides of the map"
    );
    // The card of an uninstalled package says nothing: never "takes everything".
    assert_eq!(one.fit, api::FitView::Unknown {});
    // Unmap one field: applied as version 2, by the person, kept where the host reads it.
    let field = contract
        .line
        .iter()
        .find(|l| !schema.field(&l.field).unwrap().required)
        .map(|l| l.field.clone())
        .unwrap();
    let alice = person("alice");
    run(async {
        step(
            &ports,
            &alice,
            api::SetupEdit::ContractLine {
                output: "example-db".into(),
                field: field.clone(),
                part: None,
            },
        )
        .await
        .unwrap();
    });
    let after = view(&ports);
    let kept = after.outputs[0].contract.as_ref().unwrap();
    assert_eq!(kept.cite, "example-db@2");
    assert!(kept.lines.iter().all(|l| l.field != field));
    // Unmapping a field the output can't do without is refused; nothing changes.
    let required = contract
        .line
        .iter()
        .find(|l| schema.field(&l.field).unwrap().required)
        .map(|l| l.field.clone());
    if let Some(required) = required {
        run(async {
            let refused = step(
                &ports,
                &alice,
                api::SetupEdit::ContractLine {
                    output: "example-db".into(),
                    field: required,
                    part: None,
                },
            )
            .await;
            assert!(
                matches!(refused, Err(_) | Ok(api::Progress::Failed { .. })),
                "{refused:?}"
            );
        });
        assert_eq!(
            view(&ports).outputs[0].contract.as_ref().unwrap().cite,
            "example-db@2"
        );
    }
    // Several lines signed at once from the map: one version, by the person.
    let back = contract
        .line
        .iter()
        .find(|l| l.field == field)
        .unwrap()
        .clone();
    run(async {
        step(
            &ports,
            &alice,
            api::SetupEdit::ContractLines {
                output: "example-db".into(),
                lines: vec![api::LineChange {
                    field: back.field.clone(),
                    part: Some(back.part.clone()),
                }],
            },
        )
        .await
        .unwrap();
    });
    let signed = view(&ports).outputs[0].contract.clone().unwrap();
    assert_eq!(signed.cite, "example-db@3");
    assert!(
        signed
            .lines
            .iter()
            .any(|l| l.field == back.field && l.by == "alice")
    );
    // Will send under lines not signed: their fit, and in plain words why nothing is rendered
    // here (no reading and no installed package); hostile lines are refused, never run.
    let lines: Vec<api::PreviewLine> = signed
        .lines
        .iter()
        .map(|l| api::PreviewLine {
            part: l.part.clone(),
            field: l.field.clone(),
        })
        .collect();
    let api::LookReply::OutputPreview(will) = ports
        .look_now(
            api::LookQuery::OutputPreview {
                output: "example-db".into(),
                lines: lines.clone(),
            },
            budget(),
        )
        .unwrap()
    else {
        panic!("not a preview")
    };
    assert!(
        will.items.is_empty() && will.unavailable.is_some(),
        "{will:?}"
    );
    for bad in [
        api::PreviewLine {
            part: "value".into(),
            field: "reading.x; drop table y".into(),
        },
        api::PreviewLine {
            part: "no-such-part".into(),
            field: back.field.clone(),
        },
    ] {
        assert!(
            ports
                .look_now(
                    api::LookQuery::OutputPreview {
                        output: "example-db".into(),
                        lines: vec![bad]
                    },
                    budget(),
                )
                .is_err()
        );
    }
    // A contract change for an output with no signed contract is not found.
    run(async {
        assert!(
            step(
                &ports,
                &alice,
                api::SetupEdit::ContractLine {
                    output: "no-such-output".into(),
                    field: field.clone(),
                    part: None,
                },
            )
            .await
            .is_err()
        );
    });
}

/// A contract is read only on the exact edge-schema version it was signed on: one signed on a
/// version this Kyubi does not have says to re-sign, shows no preview and takes no line edit.
#[test]
fn a_contract_signed_on_another_edge_schema_version_says_re_sign() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let mut signed = draft(&ports).draft;
    signed.site_name = Some("Example site".into());
    signed.outputs = vec![
        serde_json::from_value(serde_json::json!({
            "id": "example-db", "adapter": "example-postgres", "version": "1.0.0",
            "values": {}, "secrets": {}, "points": [], "found": [], "test": null, "replaces": false
        }))
        .unwrap(),
    ];
    std::fs::write(
        kyubi_collector::state::dir(&config).join("setup-draft.json"),
        serde_json::to_vec(&signed).unwrap(),
    )
    .unwrap();
    let central = kyubi_output_mapping::Central::shipped().unwrap();
    let (library, _) = kyubi_collector::output_contracts::library().unwrap();
    let schema = library.get("sql-context").unwrap();
    let mut contract =
        kyubi_output_mapping::Contract::propose("example-db", schema, &central, None);
    contract.version = 1;
    // Signed on a version of the edge schema this Kyubi does not have.
    contract.base = format!("sql-context@{}", schema.version + 1);
    let folder = kyubi_collector::output_contracts::folder(&config);
    std::fs::create_dir_all(&folder).unwrap();
    kyubi_fs::save(
        &folder.join("example-db.json"),
        &serde_json::to_vec(&contract).unwrap(),
    )
    .unwrap();
    // In plain words, with the output's name: no versions, ids or settings names.
    let resign = "example-db was signed on a newer form: sign it again".to_owned();
    let api::LookReply::OutputContracts(view) = ports
        .look_now(api::LookQuery::OutputContracts {}, budget())
        .unwrap()
    else {
        panic!("not the contracts")
    };
    let one = &view.outputs[0];
    assert_eq!(one.paused.as_deref(), Some(resign.as_str()));
    // Not seen by the engine yet: no start is made up.
    assert_eq!(one.paused_since_ms, None);
    assert!(one.proposal.is_none(), "no proposal on another version");
    assert!(one.fields.is_empty(), "no map on another version");
    // The engine holds it from when it decided to: that start reaches the contracts view, so a
    // later hold of the same output is told apart from this one.
    let held = |since: i64| kyubi_adapter_contract::operations::Snapshot {
        storage: None,
        version: 1,
        instance: kyubi_core::SeqId::FIRST,
        at: kyubi_core::TimestampMs::new(since),
        phase: kyubi_adapter_contract::operations::Phase::Running,
        sealed_values: 0,
        sealed_payload_bytes: 0,
        sealed_gaps: 0,
        values_rate: None,
        payload_rate: None,
        append: None,
        worst_append: None,
        append_failures: 0,
        raw_head: None,
        sources: vec![],
        decision: None,
        faces: vec![kyubi_adapter_contract::operations::FaceStatus {
            peer_versions: vec![],
            name: "example-db".into(),
            broker: None,
            link: None,
            acknowledged: None,
            backlog_records: None,
            puback: None,
            puback_at: None,
            down_since: Some(kyubi_core::TimestampMs::new(since)),
            diagnostic: Some(resign.clone()),
            state: Some("held".into()),
            next_try: None,
            sizes: None,
            unchecked: Vec::new(),
        }],
    };
    let since = |at: i64| {
        kyubi_collector::operations::write(&kyubi_collector::state::dir(&config), &held(at))
            .unwrap();
        let api::LookReply::OutputContracts(view) = ports
            .look_now(api::LookQuery::OutputContracts {}, budget())
            .unwrap()
        else {
            panic!("not the contracts")
        };
        view.outputs[0].paused_since_ms
    };
    assert_eq!(since(7_000), Some(7_000));
    assert_eq!(since(9_000), Some(9_000), "a later hold has its own start");
    let lines: Vec<api::PreviewLine> = contract
        .line
        .iter()
        .map(|l| api::PreviewLine {
            part: l.part.clone(),
            field: l.field.clone(),
        })
        .collect();
    let api::LookReply::OutputPreview(will) = ports
        .look_now(
            api::LookQuery::OutputPreview {
                output: "example-db".into(),
                lines,
            },
            budget(),
        )
        .unwrap()
    else {
        panic!("not a preview")
    };
    assert!(will.items.is_empty());
    assert_eq!(will.unavailable.as_deref(), Some(resign.as_str()));
    let field = contract.line[0].field.clone();
    run(async {
        let refused = step(
            &ports,
            &person("alice"),
            api::SetupEdit::ContractLine {
                output: "example-db".into(),
                field,
                part: None,
            },
        )
        .await;
        assert!(
            matches!(refused, Err(_) | Ok(api::Progress::Failed { .. })),
            "{refused:?}"
        );
    });
    let kept = kyubi_collector::output_contracts::signed(
        folder.parent().unwrap(),
        "example-db",
        &kyubi_output_mapping::Settings::shipped().unwrap(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(kept.version, 1, "a line edit on another version is refused");
}

#[test]
fn what_arrived_at_an_output_that_is_not_configured_says_so_plainly_and_changes_nothing() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let reply = ports
        .look_now(
            api::LookQuery::OutputArrived {
                output: "example-missing".into(),
                after: None,
            },
            budget(),
        )
        .unwrap();
    let api::LookReply::OutputArrived(view) = reply else {
        panic!("{reply:?}")
    };
    assert!(view.items.is_empty() && view.next.is_none());
    assert!(
        view.unavailable
            .as_deref()
            .is_some_and(|why| why.contains("example-missing")),
        "{view:?}"
    );
}

/// The upgrade on a real box: a site whose tags were placed by the naming pattern gets the
/// inbound contract as Kyubi's proposal; signed, it keeps every placement; a name it no longer
/// reads waits unplaced (placing by the pattern leaves it out), and the rest place.
#[test]
fn placed_tags_upgrade_to_a_signed_inbound_contract_and_a_name_it_does_not_read_waits() {
    let dir = TempDir::new().unwrap();
    let config = dublin_names(dir.path());
    let ports = ports(&config);
    let first = tag_pattern(&ports, None, api::TagShow::Waiting);
    let mut pattern = first.pattern.clone();
    for (position, level) in
        pattern
            .positions
            .iter_mut()
            .zip(["site", "area", "unit", "equipment", "signal"])
    {
        position.role = level.into();
    }
    pattern.positions[0]
        .meanings
        .insert("DUB".into(), "Dublin".into());
    let evidence = first
        .evidence
        .iter()
        .find(|e| !e.needs_shift)
        .map(|e| e.id.clone())
        .unwrap_or_default();
    let place_all = |ports: &Ports| {
        let view = tag_pattern(ports, Some(pattern.clone()), api::TagShow::Fit);
        let edit = api::MappingEdit::Place {
            pattern: pattern.clone(),
            tags: vec![],
            count: view.fit,
            digest: view.fit_digest,
            cells: Default::default(),
            evidence: evidence.clone(),
            fix_past_from: None,
        };
        let tester = person("tester");
        run(async {
            let reviewed = review(ports, &tester, change(view.view, edit))
                .await
                .unwrap();
            apply(ports, &tester, reviewed).await.unwrap()
        });
        view.fit
    };
    assert_eq!(place_all(&ports), 16);
    let look = |ports: &Ports| match ports
        .look_now(api::LookQuery::SourceContracts {}, budget())
        .unwrap()
    {
        api::LookReply::SourceContracts(v) => v,
        other => panic!("{other:?}"),
    };
    let shown = look(&ports);
    let one = shown.sources.first().unwrap().clone();
    assert!(one.contract.is_none());
    assert_eq!(one.verdict, api::SourceVerdict::NotSigned {});
    assert_eq!(one.placed, 16);
    let proposal = one.proposal.clone().unwrap();
    assert!(
        one.rows
            .iter()
            .any(|r| r.part == "machine" && r.field.as_deref() == Some("equipment"))
    );
    let alice = person("alice");
    let signed = run(async {
        step(
            &ports,
            &alice,
            api::SetupEdit::SourceContractProposal {
                languages: None,
                source: one.source.clone(),
                digest: proposal.digest.clone(),
            },
        )
        .await
        .unwrap()
    });
    assert_eq!(signed, api::Progress::Complete { result: None });
    // What came in: answered for the source, bounded by the setting, each name read by the
    // signed contract; a source the box does not have answers nothing, never an error.
    let came = match ports
        .look_now(
            api::LookQuery::SourceCameIn {
                source: one.source.clone(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::SourceCameIn(v) => v,
        other => panic!("{other:?}"),
    };
    let (_, settings) = kyubi_collector::output_contracts::library().unwrap();
    assert!(came.items.len() <= settings.source.came_in);
    assert!(came.items.len() as u64 <= came.total);
    for row in &came.items {
        assert!(!row.name.is_empty());
    }
    let none = ports
        .look_now(
            api::LookQuery::SourceCameIn {
                source: "no such source; drop table x".into(),
            },
            budget(),
        )
        .unwrap();
    assert!(matches!(none, api::LookReply::SourceCameIn(v) if v.items.is_empty() && v.total == 0));
    let after = look(&ports);
    let now = &after.sources[0];
    assert_eq!(
        now.contract.as_ref().unwrap().cite,
        format!("{}@1", one.source)
    );
    // Every placement kept: reproduced by the contract or kept as it is; none lost.
    assert_eq!(now.placed, 16 + (2 - now.broken_total));
    assert_eq!(now.kept, 0, "{now:?}");
    // A person removes one machine's confirmed name: its tags wait as broken, never placed.
    let pin = now
        .contract
        .as_ref()
        .unwrap()
        .lines
        .iter()
        .find(|l| l.field == "equipment=P101")
        .unwrap()
        .field
        .clone();
    run(async {
        let done = step(
            &ports,
            &alice,
            api::SetupEdit::SourceContractLine {
                source: one.source.clone(),
                field: pin,
                part: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(done, api::Progress::Complete { result: None });
    });
    // Undo the placing; placing all again leaves the two P101 tags waiting with the reason.
    let placed = tag_pattern(&ports, Some(pattern.clone()), api::TagShow::Placed);
    let tester = person("tester");
    run(async {
        let undo = api::MappingEdit::Unplace {
            tags: placed.rows.items.iter().map(|r| r.tag.clone()).collect(),
        };
        let reviewed = review(&ports, &tester, change(placed.view, undo))
            .await
            .unwrap();
        apply(&ports, &tester, reviewed).await.unwrap();
    });
    assert_eq!(place_all(&ports), 14);
    let waiting = tag_pattern(&ports, Some(pattern.clone()), api::TagShow::Waiting);
    let held: Vec<_> = waiting
        .rows
        .items
        .iter()
        .filter(|r| r.why.starts_with("contract broken:"))
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(held, ["DUB-PK1-U1-P101-PRS", "DUB-PK1-U1-P101-SPD"]);
    let last = look(&ports);
    assert_eq!(
        last.sources[0].contract.as_ref().unwrap().cite,
        format!("{}@2", one.source)
    );
    assert!(matches!(
        last.sources[0].verdict,
        api::SourceVerdict::SomeWait { .. }
    ));
}
