//! Writes through the real engine's door port: a request, approval or refusal is checked on
//! the gateway policy the person saw and handed to the gateway's inbox as one file; nothing is
//! sent from here. Who may ask and who may approve come from the gateway's settings.
use super::*;
use kyubi_adapter_contract::adapter_write::InboxCommand;

const POLICY: &str = "5eed000000000000000000000000000000000000000000000000000000000001";

/// A box with a gateway (points, requesters, approvers), its policy in force and an inbox.
fn gateway_box(dir: &Path, inbox: bool) -> (PathBuf, PathBuf) {
    let config = stored_prefill(dir);
    let write_dir = dir.join("gateway-write");
    let mut screens = include_str!("../../../config/screens.toml")
        .replace("gateway = \"\"", "gateway = \"gateway.toml\"");
    if inbox {
        screens = screens.replace("write_inbox = \"\"", "write_inbox = \"inbox\"");
    }
    std::fs::write(config.parent().unwrap().join("screens.toml"), screens).unwrap();
    std::fs::write(
        config.parent().unwrap().join("gateway.toml"),
        format!(
            "edge = \"edge-test\"\nwrite_dir = {:?}\nrequesters = [\"ann\"]\napprovers = [\"bea\"]\n[[points]]\nalias = \"speed-sp\"\ndevice = \"pump-1\"\nendpoint = \"127.0.0.1:1883\"\naddress = \"pump-1/speed_sp\"\nminimum = -100\nmaximum = 100\nmax_step = 10\nttl_ms = 600000\nobservation_age_ms = 60000\nwrite_timeout_ms = 5000\nconfirmation_timeout_ms = 5000\n",
            write_dir.display().to_string()
        ),
    )
    .unwrap();
    let policies = write_dir.with_extension("policies");
    std::fs::create_dir_all(&policies).unwrap();
    std::fs::write(policies.join("current"), POLICY).unwrap();
    let folder = config.parent().unwrap().join("inbox");
    std::fs::create_dir_all(&folder).unwrap();
    (config, folder)
}

fn policy() -> api::Digest {
    serde_json::from_value(serde_json::json!(POLICY)).unwrap()
}

fn change(id: &str, digest: api::Digest, change: api::WriteChange) -> api::WriteChangeRequest {
    api::WriteChangeRequest {
        resource: api::WriteResource::Write,
        candidate: api::Artifact {
            id: api::Name::new(id).unwrap(),
            digest,
        },
        change,
    }
}

fn request(value: i64) -> api::WriteChange {
    api::WriteChange::Request {
        point: "speed-sp".into(),
        value,
        reason: "slow down for the change-over".into(),
        replace: false,
    }
}

async fn hand_over(
    ports: &Ports,
    who: &api::Caller,
    asked: api::WriteChangeRequest,
) -> Result<api::Progress, api::Error> {
    let api::ReviewResult::Ready(review) = api::Writes::review(ports, who, asked).await? else {
        panic!("reviews are immediate");
    };
    assert!(!review.approval_required);
    let job = api::Writes::apply(
        ports,
        who,
        api::Apply {
            digest: review.digest,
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

fn left(folder: &Path) -> Vec<InboxCommand> {
    let mut names: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    names.sort();
    names
        .iter()
        .map(|p| serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap())
        .collect()
}

#[test]
fn a_request_and_an_approval_are_left_in_the_gateways_inbox() {
    let dir = TempDir::new().unwrap();
    let (config, inbox) = gateway_box(dir.path(), true);
    let ports = ports(&config);
    run(async {
        let api::LookReply::Writes(seen) = api::Look::look(
            ports.as_ref(),
            &person("ann"),
            api::LookQuery::Writes {},
            budget(),
        )
        .await
        .unwrap() else {
            panic!("not a writes reply")
        };
        assert_eq!(seen.policy.as_deref(), Some(POLICY));
        assert!(seen.you_request && !seen.you_approve);
        let done = hand_over(
            &ports,
            &person("ann"),
            change("speed-sp", policy(), request(-5)),
        )
        .await
        .unwrap();
        assert!(matches!(done, api::Progress::Complete { .. }), "{done:?}");
        let commands = left(&inbox);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].actor, "ann");
        assert_eq!(commands[0].action, "request");
        let body = &commands[0].body;
        assert_eq!(body["target"], "speed-sp");
        assert_eq!(body["value"], -5);
        assert_eq!(body["policy_digest"], POLICY);
        assert_eq!(
            body["expires_at_ms"].as_i64().unwrap() - body["issued_at_ms"].as_i64().unwrap(),
            600_000
        );
        let id = body["id"].as_str().unwrap().to_owned();
        for action in [
            api::WriteChange::Approve { id: id.clone() },
            api::WriteChange::Refuse { id: id.clone() },
        ] {
            hand_over(&ports, &person("bea"), change(&id, policy(), action))
                .await
                .unwrap();
        }
        let commands = left(&inbox);
        assert_eq!(
            commands
                .iter()
                .map(|c| (c.actor.as_str(), c.action.as_str()))
                .collect::<Vec<_>>(),
            [("ann", "request"), ("bea", "approve"), ("bea", "refuse")]
        );
        assert_eq!(
            commands[1].body,
            serde_json::json!({"id": id, "policy_digest": POLICY})
        );
    });
}

#[test]
fn who_may_ask_or_approve_and_on_which_policy_is_checked_before_anything_is_left() {
    let dir = TempDir::new().unwrap();
    let (config, inbox) = gateway_box(dir.path(), true);
    let ports = ports(&config);
    run(async {
        let refused = |who: &'static str, asked: api::WriteChangeRequest| {
            let ports = ports.clone();
            async move {
                api::Writes::review(ports.as_ref(), &person(who), asked)
                    .await
                    .err()
            }
        };
        // Only a requester asks; only an approver approves or refuses.
        assert_eq!(
            refused("bea", change("speed-sp", policy(), request(1))).await,
            Some(api::Error::Forbidden)
        );
        assert_eq!(
            refused(
                "ann",
                change(
                    "w-1",
                    policy(),
                    api::WriteChange::Approve { id: "w-1".into() }
                )
            )
            .await,
            Some(api::Error::Forbidden)
        );
        // A policy changed since it was seen.
        let other: api::Digest =
            serde_json::from_value(serde_json::json!("ab".repeat(32))).unwrap();
        assert_eq!(
            refused("ann", change("speed-sp", other, request(1))).await,
            Some(api::Error::Conflict)
        );
        // A point that is not writable, a value outside the point's type, an empty reason,
        // and a candidate that does not name the change.
        let mut not_writable = change("valve", policy(), request(1));
        if let api::WriteChange::Request { point, .. } = &mut not_writable.change {
            *point = "valve".into();
        }
        assert_eq!(
            refused("ann", not_writable).await,
            Some(api::Error::NotFound)
        );
        assert_eq!(
            refused("ann", change("speed-sp", policy(), request(40_000))).await,
            Some(api::Error::InvalidRequest)
        );
        let mut empty = change("speed-sp", policy(), request(1));
        if let api::WriteChange::Request { reason, .. } = &mut empty.change {
            *reason = " ".into();
        }
        assert_eq!(
            refused("ann", empty).await,
            Some(api::Error::InvalidRequest)
        );
        assert_eq!(
            refused(
                "bea",
                change(
                    "w-2",
                    policy(),
                    api::WriteChange::Refuse { id: "w-1".into() }
                )
            )
            .await,
            Some(api::Error::InvalidRequest)
        );
        // A review is applied only by its own person, once; used by anyone else it is burned.
        let reviewed = || async {
            let api::ReviewResult::Ready(review) = api::Writes::review(
                ports.as_ref(),
                &person("ann"),
                change("speed-sp", policy(), request(3)),
            )
            .await
            .unwrap() else {
                panic!("reviews are immediate")
            };
            review.digest
        };
        let apply = |who: &'static str, digest: api::Digest| {
            let ports = ports.clone();
            async move {
                api::Writes::apply(
                    ports.as_ref(),
                    &person(who),
                    api::Apply {
                        digest,
                        approvals: vec![],
                    },
                )
                .await
                .err()
            }
        };
        let burned = reviewed().await;
        assert_eq!(
            apply("bea", burned).await,
            Some(api::Error::UnknownReview)
        );
        assert_eq!(apply("ann", burned).await, Some(api::Error::UnknownReview));
        let digest = reviewed().await;
        assert_eq!(apply("ann", digest).await, None);
        assert_eq!(apply("ann", digest).await, Some(api::Error::UnknownReview));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(left(&inbox).len(), 1);
    });
}

#[test]
fn without_an_inbox_or_a_running_gateway_writes_cannot_be_asked_for() {
    let dir = TempDir::new().unwrap();
    let (config, _) = gateway_box(dir.path(), false);
    let no_inbox = ports(&config);
    run(async {
        assert_eq!(
            api::Writes::review(
                no_inbox.as_ref(),
                &person("ann"),
                change("speed-sp", policy(), request(1))
            )
            .await
            .err(),
            Some(api::Error::Unsupported)
        );
    });
    let dir = TempDir::new().unwrap();
    let (config, _) = gateway_box(dir.path(), true);
    std::fs::remove_file(dir.path().join("gateway-write.policies/current")).unwrap();
    let stopped = ports(&config);
    run(async {
        assert_eq!(
            api::Writes::review(
                stopped.as_ref(),
                &person("ann"),
                change("speed-sp", policy(), request(1))
            )
            .await
            .err(),
            Some(api::Error::Unavailable)
        );
    });
}
