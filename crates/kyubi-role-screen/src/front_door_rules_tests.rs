//! Rule changes through the real engine's door ports with a stand-in rule book (the book is
//! the rules role's and has its own tests): a change is checked on review, held, checked and
//! recorded again by its job; the person who asked for a version cannot approve it alone; a
//! rules review is never applied through another group's port.
use super::*;
use std::sync::Mutex as StdMutex;

#[derive(Default)]
struct Book {
    recorded: StdMutex<Vec<(String, api::RuleChange)>>,
    /// The sentence the waiting version was asked with; the default rule's when empty.
    sentence: StdMutex<String>,
    /// Holds sealed by Kyubi: the tags each waits for, empty for a start.
    held: StdMutex<Vec<Vec<String>>>,
}

impl Book {
    fn asking(sentence: &str) -> Self {
        let book = Self::default();
        *book.sentence.lock().unwrap() = sentence.into();
        book
    }
    fn waiting_for(&self) -> Vec<String> {
        self.held
            .lock()
            .unwrap()
            .last()
            .cloned()
            .unwrap_or_default()
    }
}

const VIEW: &str = "abababababababababababababababababababababababababababababababab";

fn view() -> api::Digest {
    serde_json::from_value(serde_json::json!(VIEW)).unwrap()
}

impl kyubi_base::role::RuleBook for Book {
    fn rules(&self, _: &Path, items: usize) -> Result<api::RulesView, api::Error> {
        Ok(api::RulesView {
            view: view(),
            items: vec![
                api::RuleSummary {
                    id: "hot-tank".into(),
                    name: "Hot tank".into(),
                    state: if self.waiting_for().is_empty() {
                        api::RuleState::Running
                    } else {
                        api::RuleState::Waiting
                    },
                    since_ms: None,
                    summary: "For each tank, raise a flag when temperature is above 80.".into(),
                    cross_site: false,
                    waiting: true,
                    waiting_for: self.waiting_for(),
                };
                items.min(3)
            ],
        })
    }
    fn rule(&self, config: &Path, id: &str) -> Result<api::RuleView, api::Error> {
        if id != "hot-tank" {
            return Err(api::Error::NotFound);
        }
        let mut sentence = self.sentence.lock().unwrap().clone();
        if sentence.is_empty() {
            sentence = "For each tank, raise a flag when temperature is above 80".into();
        }
        Ok(api::RuleView {
            view: view(),
            rule: self.rules(config, 1)?.items.remove(0),
            site: "edge-test".into(),
            origin: api::RuleOrigin::Ask,
            version: 1,
            approved_by: Some("bob".into()),
            asked: None,
            when: vec![],
            only_if: vec![],
            then: vec![],
            would_have_fired: None,
            tests: Vec::new(),
            proposed: Some(api::RuleProposed {
                version: 2,
                asked: sentence,
                before: vec![],
                after: vec![],
            }),
            versions: vec![],
            git: None,
            file: None,
            sites: vec![],
        })
    }
    fn check(
        &self,
        _: &Path,
        person: &str,
        change: &api::RuleChangeRequest,
    ) -> Result<bool, api::Error> {
        if change.candidate.digest != view() {
            return Err(api::Error::Conflict);
        }
        Ok(matches!(change.change, api::RuleChange::Send { .. }) && person == "alice")
    }
    fn record(
        &self,
        config: &kyubi_collector::definitions_log::Writing,
        person: &str,
        change: &api::RuleChangeRequest,
        _: i64,
    ) -> Result<(), api::Error> {
        if self.check(config.config(), person, change)? {
            return Err(api::Error::ApprovalRequired);
        }
        self.recorded
            .lock()
            .unwrap()
            .push((person.into(), change.change.clone()));
        Ok(())
    }
    fn propose(
        &self,
        _: &kyubi_collector::definitions_log::Writing,
        _: &str,
        _: &str,
        _: &[u8],
        _: i64,
    ) -> Result<(String, u32), api::Error> {
        Err(api::Error::Unsupported)
    }
    fn hold(
        &self,
        _: &kyubi_collector::definitions_log::Writing,
        rule: &str,
        waiting_for: &[String],
        _: i64,
    ) -> Result<bool, api::Error> {
        assert_eq!(rule, "hot-tank");
        let mut held = self.held.lock().unwrap();
        let now = held.last().cloned().unwrap_or_default();
        if waiting_for.is_empty() && now.is_empty() || now == waiting_for {
            return Ok(false);
        }
        held.push(waiting_for.to_vec());
        Ok(true)
    }
}

fn change(digest: api::Digest, change: api::RuleChange) -> api::RuleChangeRequest {
    api::RuleChangeRequest {
        resource: api::RuleResource::Rule,
        candidate: api::Artifact {
            id: api::Name::new("hot-tank").unwrap(),
            digest,
        },
        change,
    }
}

async fn apply_rule(
    ports: &Ports,
    who: &api::Caller,
    digest: api::Digest,
) -> Result<api::Progress, api::Error> {
    let job = api::Rules::apply(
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
                Ok(api::Progress::Queued) => tokio::time::sleep(Duration::from_millis(10)).await,
                other => return other,
            }
        }
    })
    .await
    .expect("the change did not finish")
}

fn ready(result: api::ReviewResult) -> api::Review {
    match result {
        api::ReviewResult::Ready(review) => review,
        api::ReviewResult::Job(_) => panic!("reviews are immediate"),
    }
}

#[test]
fn without_the_rules_role_the_rules_are_not_offered() {
    let dir = TempDir::new().unwrap();
    let ports = ports(&config_in(dir.path()));
    *ports.rule_book.lock().unwrap() = None;
    assert_eq!(
        ports.look_now(api::LookQuery::Rules {}, budget()).err(),
        Some(api::Error::Unsupported)
    );
}

#[test]
fn rules_are_read_within_the_page_budget_from_the_rule_book() {
    let dir = TempDir::new().unwrap();
    let ports = ports(&config_in(dir.path()));
    ports.use_rule_book(Arc::new(Book::default()));
    let mut small = budget();
    small.items = NonZeroUsize::new(2).unwrap();
    match ports.look_now(api::LookQuery::Rules {}, small).unwrap() {
        api::LookReply::Rules(view) => assert_eq!(view.items.len(), 2),
        other => panic!("{other:?}"),
    }
    let other = api::LookQuery::Rule {
        id: api::Name::new("other").unwrap(),
    };
    assert_eq!(
        ports.look_now(other, budget()).err(),
        Some(api::Error::NotFound)
    );
}

#[test]
fn a_rule_change_is_reviewed_on_its_view_and_recorded_by_its_job() {
    let dir = TempDir::new().unwrap();
    let ports = ports(&config_in(dir.path()));
    let book = Arc::new(Book::default());
    ports.use_rule_book(book.clone());
    let (alice, bob) = (person("alice"), person("bob"));
    run(async {
        // Stale view: refused at review, nothing held.
        let stale = change(
            api::Digest(kyubi_core::Hash32::from_bytes([1; 32])),
            api::RuleChange::Pause {},
        );
        assert_eq!(
            api::Rules::review(&*ports, &bob, stale).await.err(),
            Some(api::Error::Conflict)
        );

        // The person who asked sends alone: the review says so, and apply refuses.
        let own = ready(
            api::Rules::review(
                &*ports,
                &alice,
                change(view(), api::RuleChange::Send { version: 2 }),
            )
            .await
            .unwrap(),
        );
        assert!(own.approval_required);
        assert_eq!(
            apply_rule(&ports, &alice, own.digest).await.err(),
            Some(api::Error::ApprovalRequired)
        );

        // Another person: recorded by the job, under the person who applied it.
        let theirs = ready(
            api::Rules::review(
                &*ports,
                &bob,
                change(view(), api::RuleChange::Send { version: 2 }),
            )
            .await
            .unwrap(),
        );
        assert!(!theirs.approval_required);
        // Never applied through another group's port, nor by another person.
        assert_eq!(
            apply_rule(&ports, &alice, theirs.digest).await.err(),
            Some(api::Error::UnknownReview)
        );
        let paused = ready(
            api::Rules::review(&*ports, &bob, change(view(), api::RuleChange::Pause {}))
                .await
                .unwrap(),
        );
        assert_eq!(
            api::SetUp::apply(
                &*ports,
                &bob,
                api::Apply {
                    digest: paused.digest,
                    approvals: vec![],
                    signature: None,
                }
            )
            .await
            .err(),
            Some(api::Error::UnknownReview)
        );
        let again = ready(
            api::Rules::review(&*ports, &bob, change(view(), api::RuleChange::Pause {}))
                .await
                .unwrap(),
        );
        assert_eq!(
            apply_rule(&ports, &bob, again.digest).await,
            Ok(api::Progress::Complete { result: None })
        );
        // An applied review is used up.
        assert_eq!(
            apply_rule(&ports, &bob, again.digest).await.err(),
            Some(api::Error::UnknownReview)
        );
    });
    assert_eq!(
        *book.recorded.lock().unwrap(),
        [("bob".to_owned(), api::RuleChange::Pause {})]
    );
}

/// A rule sent with a red name is refused by the engine; with an amber one (a valid name not
/// in the model yet) it is kept, held by Kyubi as waiting, and starts on its own once the
/// model has the name.
#[test]
fn the_engine_refuses_red_names_and_holds_a_rule_until_its_amber_names_exist() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    let ports = ports(&config);
    let bob = person("bob");
    let send = || change(view(), api::RuleChange::Send { version: 2 });
    // Red: not a tag name of this site's pattern. Refused at review, nothing recorded.
    let red = Arc::new(Book::asking("flag ZZZZZZ-1 above 6 bar"));
    ports.use_rule_book(red.clone());
    assert!(
        !ports
            .rule_names("flag ZZZZZZ-1 above 6 bar")
            .unwrap()
            .errors
            .is_empty()
    );
    run(async {
        assert_eq!(
            api::Rules::review(&*ports, &bob, send()).await.err(),
            Some(api::Error::Refused(api::Reason::RuleNamesUnknown))
        );
    });
    assert!(red.recorded.lock().unwrap().is_empty());
    // Amber: kept, and held until PT-205 exists; the rules list says what it waits for.
    let amber = Arc::new(Book::asking("flag PT-205 above 6 bar"));
    ports.use_rule_book(amber.clone());
    run(async {
        let review = ready(api::Rules::review(&*ports, &bob, send()).await.unwrap());
        assert_eq!(
            apply_rule(&ports, &bob, review.digest).await,
            Ok(api::Progress::Complete { result: None })
        );
    });
    assert_eq!(amber.recorded.lock().unwrap().len(), 1);
    assert_eq!(amber.waiting_for(), vec!["PT-205".to_owned()]);
    match ports.look_now(api::LookQuery::Rules {}, budget()).unwrap() {
        api::LookReply::Rules(view) => {
            assert_eq!(view.items[0].state, api::RuleState::Waiting);
            assert_eq!(view.items[0].waiting_for, vec!["PT-205".to_owned()]);
        }
        other => panic!("{other:?}"),
    }
    // Not in the model yet: it stays held.
    assert_eq!(ports.wake_waiting_rules(), Ok(0));
    assert_eq!(amber.waiting_for(), vec!["PT-205".to_owned()]);
    // Held for a name the model has: it starts on its own, and the start is the book's record.
    let real = unsure(&ports).page.items[0].name.clone();
    let present = Arc::new(Book::asking(&format!("flag {real} above 6 bar")));
    present.held.lock().unwrap().push(vec![real.clone()]);
    ports.use_rule_book(present.clone());
    assert_eq!(ports.wake_waiting_rules(), Ok(1));
    assert!(present.waiting_for().is_empty());
    assert_eq!(present.held.lock().unwrap().len(), 2);
    assert_eq!(ports.wake_waiting_rules(), Ok(0));
}
