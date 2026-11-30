//! Exercise the native server codec, independently of a package backend.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter_sink::{DeliveryPolicy, Lost, MappingRow, Outcome, Reply},
    connection_setup::SetupDraft,
};
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_sink_process::{
    Error,
    server::{self, Backend},
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Default)]
struct Native {
    fail: bool,
    refuse: bool,
    /// Accept deliveries, using at most this many messages in flight.
    limit: Option<usize>,
    window: Option<usize>,
    opened: bool,
    maintained: bool,
    closed: bool,
    /// Refuse the first delivery (at its second record), then confirm.
    refuse_first: bool,
    /// What each delivery, in turn, says its records lost.
    lose: std::collections::VecDeque<Option<Lost>>,
    /// What the delivery that just ended lost, taken by the server.
    lost: Option<Lost>,
}
#[async_trait]
impl Backend for Native {
    async fn validate(&mut self, _: SetupDraft) -> Result<(), Error> {
        Ok(())
    }
    async fn open(
        &mut self,
        _: LogId,
        settings: SetupDraft,
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        assert_eq!(settings.values["token"], "fixture:token");
        assert!(
            credentials
                .get("token")
                .is_some_and(|secret| secret.expose() == "PRIVATE-CREDENTIAL-CANARY")
        );
        self.opened = true;
        if self.fail {
            return Err(Error::Detail(
                "broker rejected login PRIVATE-CREDENTIAL-CANARY\ncheck destination".into(),
            ));
        }
        Ok(())
    }
    fn window(&mut self, in_flight: std::num::NonZeroUsize) -> std::num::NonZeroUsize {
        let used = in_flight.get().min(self.limit.unwrap_or(usize::MAX));
        self.window = Some(used);
        used.try_into().unwrap()
    }
    fn lost(&mut self) -> Option<Lost> {
        self.lost.take()
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        if let Some(lost) = self.lose.pop_front() {
            self.lost = lost;
        }
        if std::mem::take(&mut self.refuse_first) {
            return Err(Error::Refused {
                at: envelopes[1].id(),
                reason: "never accepted".into(),
            });
        }
        if self.limit.is_some() {
            return Ok(envelopes.last().unwrap().id());
        }
        if self.refuse {
            return Err(Error::Refused {
                at: envelopes[1].id(),
                reason: "value too long for column PRIVATE-CREDENTIAL-CANARY".into(),
            });
        }
        Err(Error::Protocol)
    }
    async fn preview(
        &mut self,
        _: Vec<Envelope>,
        _: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
        limit: std::num::NonZeroUsize,
    ) -> Result<(Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, u64), Error> {
        let item = |n: usize| kyubi_adapter_contract::adapter_sink::PreviewItem {
            place: format!("INSERT INTO table_{n}"),
            pieces: vec![kyubi_adapter_contract::adapter_sink::PreviewPiece {
                text: "x".repeat(500),
                field: None,
                value: None,
            }],
        };
        Ok(((0..limit.get()).map(item).collect(), 5))
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        self.maintained = true;
        Ok(())
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.closed = true;
        Ok(())
    }
}

#[tokio::test]
async fn package_failure_preserves_cause_but_never_credential_or_control_characters() {
    let policy: DeliveryPolicy = toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    let request = serde_json::json!({"version":1,"request_id":1,"operation":{
        "op":"open","log":kyubi_core::testing::sample_log().to_string(),
        "settings":{"adapter":"fixture","values":{"token":"fixture:token"}},
        "mappings":[],"credentials":{"token":"PRIVATE-CREDENTIAL-CANARY"}
    }});
    let mut native = Native {
        fail: true,
        ..Native::default()
    };
    let mut output = vec![];
    let input = format!("{request}\n");
    assert!(
        server::serve(input.as_bytes(), &mut output, &mut native, policy)
            .await
            .is_err()
    );
    let reply: Reply = serde_json::from_slice(&output).unwrap();
    let Outcome::Rejected { reason } = reply.outcome else {
        panic!("missing cause")
    };
    assert!(reason.contains("broker rejected login"));
    assert!(reason.contains("[redacted]"));
    assert!(!reason.contains("PRIVATE-CREDENTIAL-CANARY"));
    assert!(!reason.chars().any(char::is_control));
    assert!(native.closed);
}

#[tokio::test]
async fn native_server_accepts_private_open_and_correlated_lifecycle_without_echoing_credentials() {
    let policy: DeliveryPolicy = toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    let (client, package) = tokio::io::duplex(4096);
    let (input, output) = tokio::io::split(package);
    let task = tokio::spawn(async move {
        let mut native = Native::default();
        let result = server::serve(input, output, &mut native, policy).await;
        (result, native)
    });
    let (input, mut output) = tokio::io::split(client);
    let mut input = BufReader::new(input);
    let settings = serde_json::json!({"adapter":"fixture", "values":{"token":"fixture:token"}});
    let operations = [
        serde_json::json!({"op":"validate", "settings":settings}),
        serde_json::json!({"op":"open", "log":kyubi_core::testing::sample_log().to_string(), "settings":settings, "mappings":[], "credentials":{"token":"PRIVATE-CREDENTIAL-CANARY"}}),
        serde_json::json!({"op":"maintain"}),
        serde_json::json!({"op":"close"}),
    ];
    let outcomes = [
        Outcome::Valid {},
        Outcome::Opened {},
        Outcome::Maintained {},
        Outcome::Closed {},
    ];
    for (index, (operation, outcome)) in operations.into_iter().zip(outcomes).enumerate() {
        let id = index as u64 + 1;
        let request = serde_json::json!({"version":1, "request_id":id, "operation":operation});
        output
            .write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
        let mut line = String::new();
        assert!(input.read_line(&mut line).await.unwrap() > 0);
        assert!(!line.contains("PRIVATE-CREDENTIAL-CANARY"));
        let reply: Reply = serde_json::from_str(&line).unwrap();
        assert_eq!(reply.request_id, id);
        assert_eq!(reply.outcome, outcome);
    }
    let (result, native) = task.await.unwrap();
    result.unwrap();
    assert!(native.opened && native.maintained && native.closed);
}

#[tokio::test]
async fn a_record_never_accepted_is_an_answer_and_the_session_stays_open() {
    let policy: DeliveryPolicy = toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    let log = kyubi_core::testing::sample_log();
    let envelopes: Vec<Vec<u8>> = kyubi_core::testing::sealed_chain(&log, 3)
        .iter()
        .map(Envelope::to_bytes)
        .collect();
    let settings = serde_json::json!({"adapter":"fixture", "values":{"token":"fixture:token"}});
    let input: String = [
        serde_json::json!({"op":"open", "log":log.to_string(), "settings":settings, "mappings":[], "credentials":{"token":"PRIVATE-CREDENTIAL-CANARY"}}),
        serde_json::json!({"op":"deliver", "envelopes":envelopes}),
        serde_json::json!({"op":"maintain"}),
        serde_json::json!({"op":"close"}),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, operation)| {
        format!(
            "{}\n",
            serde_json::json!({"version":1, "request_id":index + 1, "operation":operation})
        )
    })
    .collect();
    let mut native = Native {
        refuse: true,
        ..Native::default()
    };
    let mut output = vec![];
    server::serve(input.as_bytes(), &mut output, &mut native, policy)
        .await
        .unwrap();
    let replies: Vec<Reply> = output
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    let Outcome::Refused { at, reason } = &replies[1].outcome else {
        panic!("refusal expected, got {:?}", replies[1].outcome)
    };
    assert_eq!(*at, 2);
    assert!(reason.contains("value too long") && !reason.contains("PRIVATE-CREDENTIAL-CANARY"));
    assert_eq!(replies[2].outcome, Outcome::Maintained {});
    assert_eq!(replies[3].outcome, Outcome::Closed {});
    assert!(native.maintained && native.closed);
}

#[tokio::test]
async fn the_hosts_window_reaches_the_package_and_the_one_it_used_comes_back() {
    let policy: DeliveryPolicy = toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    let log = kyubi_core::testing::sample_log();
    let envelopes: Vec<Vec<u8>> = kyubi_core::testing::sealed_chain(&log, 3)
        .iter()
        .map(Envelope::to_bytes)
        .collect();
    let settings = serde_json::json!({"adapter":"fixture", "values":{"token":"fixture:token"}});
    let input: String = [
        serde_json::json!({"op":"open", "log":log.to_string(), "settings":settings, "mappings":[], "credentials":{"token":"PRIVATE-CREDENTIAL-CANARY"}}),
        serde_json::json!({"op":"deliver", "envelopes":envelopes, "window": 518}),
        serde_json::json!({"op":"deliver", "envelopes":envelopes}),
        serde_json::json!({"op":"close"}),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, operation)| {
        format!(
            "{}\n",
            serde_json::json!({"version":1, "request_id":index + 1, "operation":operation})
        )
    })
    .collect();
    let mut native = Native {
        limit: Some(100),
        ..Native::default()
    };
    let mut output = vec![];
    server::serve(input.as_bytes(), &mut output, &mut native, policy)
        .await
        .unwrap();
    let replies: Vec<Reply> = output
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    assert_eq!(native.window, Some(100));
    assert_eq!(
        replies[1].outcome,
        Outcome::Delivered {
            through: 3,
            window: Some(100.try_into().unwrap()),
            lost: None,
        }
    );
    // Without the host's window (an older host), the answer carries none.
    assert_eq!(
        replies[2].outcome,
        Outcome::Delivered {
            through: 3,
            window: None,
            lost: None,
        }
    );
}

#[tokio::test]
async fn a_preview_longer_than_the_answer_budget_keeps_what_fits_and_counts_the_rest() {
    let mut policy: DeliveryPolicy =
        toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    policy.response_bytes = std::num::NonZeroUsize::new(4096).unwrap();
    let log = kyubi_core::testing::sample_log();
    let envelopes: Vec<Vec<u8>> = kyubi_core::testing::sealed_chain(&log, 1)
        .iter()
        .map(Envelope::to_bytes)
        .collect();
    let settings = serde_json::json!({"adapter":"fixture", "values":{"token":"fixture:token"}});
    let input: String = [
        serde_json::json!({"op":"open", "log":log.to_string(), "settings":settings, "mappings":[], "credentials":{"token":"PRIVATE-CREDENTIAL-CANARY"}}),
        serde_json::json!({"op":"preview", "envelopes":envelopes, "lines":[], "limit":40}),
        serde_json::json!({"op":"close"}),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, operation)| {
        format!(
            "{}\n",
            serde_json::json!({"version":1, "request_id":index + 1, "operation":operation})
        )
    })
    .collect();
    let mut native = Native::default();
    let mut output = vec![];
    server::serve(input.as_bytes(), &mut output, &mut native, policy)
        .await
        .unwrap();
    let replies: Vec<Reply> = output
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    let Outcome::Previewed { items, more } = &replies[1].outcome else {
        panic!("preview expected, got {:?}", replies[1].outcome)
    };
    assert!(!items.is_empty() && items.len() < 40, "{}", items.len());
    assert_eq!(items.len() as u64 + *more, 45);
    assert_eq!(items[0].place, "INSERT INTO table_0");
}

/// Serve `operations` (after an open) to `native` under `policy`; the replies, and each reply's
/// line length.
async fn served(
    native: &mut Native,
    policy: DeliveryPolicy,
    operations: Vec<serde_json::Value>,
) -> Vec<(Reply, usize)> {
    let log = kyubi_core::testing::sample_log();
    let settings = serde_json::json!({"adapter":"fixture", "values":{"token":"fixture:token"}});
    let input: String = std::iter::once(serde_json::json!({"op":"open", "log":log.to_string(), "settings":settings, "mappings":[], "credentials":{"token":"PRIVATE-CREDENTIAL-CANARY"}}))
        .chain(operations)
        .chain(std::iter::once(serde_json::json!({"op":"close"})))
        .enumerate()
        .map(|(index, operation)| {
            format!(
                "{}\n",
                serde_json::json!({"version":1, "request_id":index + 1, "operation":operation})
            )
        })
        .collect();
    let mut output = vec![];
    server::serve(input.as_bytes(), &mut output, native, policy)
        .await
        .unwrap();
    output
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| (serde_json::from_slice(line).unwrap(), line.len()))
        .collect()
}

/// A confirmation carries what its records lost as one count and the first loss, within the
/// package's answer budget whatever the batch: 10,000 lost values and a first reason far over
/// the budget still answer in one bounded reply, the count and position intact.
#[tokio::test]
async fn a_confirmation_carries_its_losses_as_one_bounded_count() {
    let mut policy: DeliveryPolicy =
        toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    policy.response_bytes = std::num::NonZeroUsize::new(1024).unwrap();
    let log = kyubi_core::testing::sample_log();
    let envelopes: Vec<Vec<u8>> = kyubi_core::testing::sealed_chain(&log, 3)
        .iter()
        .map(Envelope::to_bytes)
        .collect();
    let first = SeqId::new(2).unwrap();
    let mut huge = Lost::one(first, "readable.value", &"\u{7}reason ".repeat(10_000));
    huge.values = 10_000;
    let mut native = Native {
        limit: Some(100),
        lose: [Some(huge), None].into(),
        ..Native::default()
    };
    let replies = served(
        &mut native,
        policy.clone(),
        vec![
            serde_json::json!({"op":"deliver", "envelopes":envelopes}),
            serde_json::json!({"op":"deliver", "envelopes":envelopes}),
        ],
    )
    .await;
    let Outcome::Delivered {
        through,
        lost: Some(lost),
        ..
    } = &replies[1].0.outcome
    else {
        panic!(
            "a confirmation with its losses, got {:?}",
            replies[1].0.outcome
        )
    };
    assert_eq!(*through, 3);
    assert_eq!((lost.values, lost.at), (10_000, 2));
    assert_eq!(lost.field, "readable.value");
    assert!(
        lost.reason.starts_with("\u{7}reason"),
        "cut, never replaced"
    );
    assert!(
        replies[1].1 <= policy.response_bytes.get(),
        "{}",
        replies[1].1
    );
    // The next delivery lost nothing: its confirmation says nothing of the last one's.
    assert_eq!(
        replies[2].0.outcome,
        Outcome::Delivered {
            through: 3,
            window: None,
            lost: None
        }
    );
}

/// A refused batch counts nothing: what it lost is never carried by the next confirmation.
#[tokio::test]
async fn a_refused_batch_hands_on_no_losses() {
    let policy: DeliveryPolicy = toml::from_str(kyubi_config::installed_sinks::DEFAULTS).unwrap();
    let log = kyubi_core::testing::sample_log();
    let envelopes: Vec<Vec<u8>> = kyubi_core::testing::sealed_chain(&log, 3)
        .iter()
        .map(Envelope::to_bytes)
        .collect();
    let mut native = Native {
        limit: Some(100),
        refuse_first: true,
        lose: [
            Some(Lost::one(SeqId::FIRST, "readable.value", "lost")),
            None,
        ]
        .into(),
        ..Native::default()
    };
    let replies = served(
        &mut native,
        policy,
        vec![
            serde_json::json!({"op":"deliver", "envelopes":envelopes}),
            serde_json::json!({"op":"deliver", "envelopes":envelopes}),
        ],
    )
    .await;
    assert!(matches!(
        replies[1].0.outcome,
        Outcome::Refused { at: 2, .. }
    ));
    assert_eq!(
        replies[2].0.outcome,
        Outcome::Delivered {
            through: 3,
            window: None,
            lost: None
        }
    );
}

/// A confirmation from a package that does not count its losses still reads, and one that
/// lost nothing is written as before.
#[test]
fn an_old_confirmation_without_losses_still_decodes() {
    let old: Outcome = serde_json::from_str(r#"{"result":"delivered","through":3}"#).unwrap();
    assert_eq!(
        old,
        Outcome::Delivered {
            through: 3,
            window: None,
            lost: None
        }
    );
    assert_eq!(
        serde_json::to_string(&old).unwrap(),
        r#"{"result":"delivered","through":3}"#
    );
}
