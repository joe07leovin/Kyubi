//! Rule changes through the real engine's door ports with a stand-in rule book (the book is
//! the rules role's and has its own tests): a change is checked on review, held, checked and
//! recorded again by its job; the person who asked for a version cannot approve it alone; a
//! rules review is never applied through another group's port.
use super::*;
use std::sync::Mutex as StdMutex;

#[derive(Default)]
struct Book {
    recorded: StdMutex<Vec<(String, api::RuleChange)>>,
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
                    state: api::RuleState::Running,
                    since_ms: None,
                    summary: "For each tank, raise a flag when temperature is above 80.".into(),
                    cross_site: false,
                    waiting: true,
                };
                items.min(3)
            ],
        })
    }
    fn rule(&self, _: &Path, id: &str) -> Result<api::RuleView, api::Error> {
        Err(if id == "hot-tank" {
            api::Error::Unavailable
        } else {
            api::Error::NotFound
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
                    approvals: vec![]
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
