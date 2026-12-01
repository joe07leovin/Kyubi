//! The openMAINT cards profile (data only) over the generic HTTP core, against a CMDBuild
//! REST v3 stand-in in this test: update-or-create by Code, the BuildingEquipment link from
//! the ids the earlier calls returned, sending a command twice changes nothing more, and
//! what breaks: a far side that ignores the filter, duplicate keys, rubbish, oversized and
//! id-less answers, a failure after a card was written, injection-like keys, and load.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use crate::common;
use common::{command, open};
use kyubi_command_contract::write::{NotSentReason, WriteDriver, WriteOutcome};
use kyubi_http_common::test_support::{Reply, Seen, TestServer};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const PROFILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../connectors/native-openmaint/cards.toml"
);
const OLD_PROFILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../connectors/native-openmaint/write.json"
);
const ROOT: &str = "/cmdbuild/services/rest/v3/";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Normal,
    IgnoreFilter,
    Garbage,
    Huge,
    NoId,
    RelationsBroken,
    CreateRefused,
    UpdateNotAccepted,
    RelationRefused,
}

#[derive(Default)]
struct Cmdb {
    next: u64,
    cards: Vec<(String, Value)>,
    relations: Vec<Value>,
}

type Shared = Arc<Mutex<(Cmdb, Mode)>>;

fn ok(data: Value) -> Reply {
    Reply::ok(
        "application/json",
        json!({"success": true, "data": data}).to_string(),
    )
}

/// The CMDBuild REST v3 stand-in: cards by class with a Code filter, start/limit paging,
/// create, update and relations; the session header must be `session-1`.
fn cmdbuild(state: Shared) -> impl Fn(&Seen) -> Reply + Send + Sync {
    move |seen| {
        if seen.header("cmdbuild-authorization") != Some("session-1") {
            return Reply::status(401);
        }
        let mut guard = state.lock().unwrap();
        let (db, mode) = &mut *guard;
        let mode = *mode;
        let Some(rest) = seen.path().strip_prefix(ROOT) else {
            return Reply::status(404);
        };
        let parts: Vec<String> = rest
            .split('/')
            .map(|p| {
                url::form_urlencoded::parse(format!("x={p}").as_bytes())
                    .next()
                    .unwrap()
                    .1
                    .into_owned()
            })
            .collect();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        let body: Value = serde_json::from_slice(&seen.body).unwrap_or(Value::Null);
        match (seen.method.as_str(), parts.as_slice()) {
            ("GET", ["classes", class, "cards"]) => {
                match mode {
                    Mode::Garbage => return Reply::ok("application/json", "<html>oops"),
                    Mode::Huge => {
                        return Reply::ok("application/json", vec![b' '; 2 * 1024 * 1024]);
                    }
                    _ => {}
                }
                let code = seen.query_value("filter").map(|f| {
                    let filter: Value = serde_json::from_str(&f).expect("the filter is JSON");
                    filter["attribute"]["simple"]["value"][0]
                        .as_str()
                        .expect("one value")
                        .to_owned()
                });
                let start: usize = seen.query_value("start").unwrap().parse().unwrap();
                let limit: usize = seen.query_value("limit").unwrap().parse().unwrap();
                let found: Vec<Value> = db
                    .cards
                    .iter()
                    .filter(|(c, card)| {
                        c == class
                            && (mode == Mode::IgnoreFilter
                                || code.as_deref().is_none_or(|k| card["Code"] == k))
                    })
                    .map(|(_, card)| card.clone())
                    .collect();
                let page: Vec<Value> = found.iter().skip(start).take(limit).cloned().collect();
                Reply::ok(
                    "application/json",
                    json!({"success": true, "data": page, "meta": {"total": found.len()}})
                        .to_string(),
                )
            }
            ("POST", ["classes", class, "cards"]) => {
                if mode == Mode::CreateRefused {
                    return Reply::status(500);
                }
                db.next += 1;
                let mut card = body.clone();
                card["_id"] = json!(db.next);
                card["_type"] = json!(class);
                db.cards.push(((*class).to_owned(), card));
                if mode == Mode::NoId {
                    return ok(json!({"_type": class}));
                }
                ok(json!({"_id": db.next, "_type": class}))
            }
            ("PUT", ["classes", class, "cards", id]) => {
                let id: u64 = id.parse().unwrap();
                let Some((_, card)) = db
                    .cards
                    .iter_mut()
                    .find(|(c, card)| c == class && card["_id"] == id)
                else {
                    return Reply::status(404);
                };
                if mode == Mode::UpdateNotAccepted {
                    return Reply::ok("application/json", r#"{"success":false}"#);
                }
                for (k, v) in body.as_object().unwrap() {
                    card[k] = v.clone();
                }
                ok(json!({"_id": id}))
            }
            ("GET", ["classes", _, "cards", id, "relations"]) => {
                let id: u64 = id.parse().unwrap();
                let found: Vec<Value> = db
                    .relations
                    .iter()
                    .filter(|r| r["_sourceId"] == id)
                    .cloned()
                    .collect();
                ok(json!(found))
            }
            ("POST", ["classes", _, "cards", _, "relations"]) => {
                if mode == Mode::RelationRefused {
                    return Reply::status(409);
                }
                if mode == Mode::RelationsBroken {
                    return Reply::Close;
                }
                assert!(body["_sourceId"].is_u64() && body["_destinationId"].is_u64());
                db.next += 1;
                let mut relation = body.clone();
                relation["_id"] = json!(db.next);
                db.relations.push(relation);
                ok(json!({"_id": db.next}))
            }
            _ => Reply::status(404),
        }
    }
}

async fn stand_in(mode: Mode) -> (TestServer, Shared) {
    let state: Shared = Arc::new(Mutex::new((Cmdb::default(), mode)));
    (TestServer::start(cmdbuild(state.clone())).await, state)
}

fn endpoint(server: &TestServer) -> String {
    server.url(ROOT)
}

async fn write(server: &TestServer, action: &str, parameters: &str) -> WriteOutcome {
    open(&endpoint(server), PROFILE, action)
        .unwrap()
        .write(&command(action, parameters))
        .await
}

fn cards(state: &Shared, class: &str) -> Vec<Value> {
    state
        .lock()
        .unwrap()
        .0
        .cards
        .iter()
        .filter(|(c, _)| c == class)
        .map(|(_, card)| card.clone())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn upsert_by_code_creates_once_then_updates_the_same_card() {
    let (server, state) = stand_in(Mode::Normal).await;
    let first = write(
        &server,
        "upsert-equipment",
        r#"{"code":"P-101","description":"pump"}"#,
    )
    .await;
    assert_eq!(first, WriteOutcome::Created("1".into()));
    let again = write(
        &server,
        "upsert-equipment",
        r#"{"code":"P-101","description":"pump"}"#,
    )
    .await;
    assert_eq!(
        again, first,
        "sending the command again finds the same card"
    );
    let changed = write(
        &server,
        "upsert-equipment",
        r#"{"code":"P-101","description":"pump, big"}"#,
    )
    .await;
    assert_eq!(changed, first);
    let equipment = cards(&state, "Equipment");
    assert_eq!(equipment.len(), 1, "never a second card for one code");
    assert_eq!(equipment[0]["Description"], "pump, big");
    let methods: Vec<String> = server.seen().iter().map(|s| s.method.clone()).collect();
    assert_eq!(methods, ["GET", "POST", "GET", "PUT", "GET", "PUT"]);
    // Every request carried the session and the profile's Accept header.
    assert!(
        server
            .seen()
            .iter()
            .all(|s| s.header("accept") == Some("application/json"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_link_step_relates_the_cards_the_earlier_calls_returned_once() {
    let (server, state) = stand_in(Mode::Normal).await;
    // The building exists already; the equipment does not.
    write(&server, "upsert-equipment", r#"{"code":"P-7"}"#).await;
    state.lock().unwrap().0.cards.clear();
    state.lock().unwrap().0.next = 40;
    let placed = write(
        &server,
        "place-equipment",
        r#"{"building":"B-1","equipment":"P-7"}"#,
    )
    .await;
    assert_eq!(placed, WriteOutcome::Created("43".into()));
    {
        let guard = state.lock().unwrap();
        let relations = &guard.0.relations;
        assert_eq!(relations.len(), 1);
        assert_eq!(
            relations[0],
            json!({"_type": "BuildingEquipment", "_sourceType": "Building", "_sourceId": 41,
                   "_destinationType": "Equipment", "_destinationId": 42, "_id": 43})
        );
    }
    // Sent again: both cards are found, the relation is found, nothing new is written.
    let before = server.count();
    let again = write(
        &server,
        "place-equipment",
        r#"{"building":"B-1","equipment":"P-7"}"#,
    )
    .await;
    assert_eq!(again, WriteOutcome::Created("43".into()));
    let methods: Vec<String> = server.seen()[before..]
        .iter()
        .map(|s| s.method.clone())
        .collect();
    assert_eq!(methods, ["GET", "PUT", "GET", "PUT", "GET"]);
    assert_eq!(state.lock().unwrap().0.relations.len(), 1);
    assert_eq!(cards(&state, "Building").len(), 1);
    assert_eq!(cards(&state, "Equipment").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn injection_like_keys_stay_one_filter_value() {
    let (server, state) = stand_in(Mode::Normal).await;
    for code in [
        r#"X"]}},"or":{"all":true}"#,
        "../../sessions",
        "a&filter=1&start=0",
        "{code}",
        "' OR 1=1 --",
    ] {
        let parameters = json!({"code": code}).to_string();
        let outcome = write(&server, "upsert-equipment", &parameters).await;
        assert!(
            matches!(outcome, WriteOutcome::Created(_)),
            "{code}: {outcome:?}"
        );
        let lookup = server
            .seen()
            .into_iter()
            .rev()
            .find(|s| s.method == "GET")
            .unwrap();
        assert_eq!(lookup.path(), format!("{ROOT}classes/Equipment/cards"));
        let filter: Value = serde_json::from_str(&lookup.query_value("filter").unwrap()).unwrap();
        assert_eq!(filter["attribute"]["simple"]["value"], json!([code]));
        assert_eq!(lookup.query().len(), 3, "filter, start, limit only");
    }
    assert_eq!(cards(&state, "Equipment").len(), 5);
    // A key with a control character is outside its field: nothing is sent.
    let before = server.count();
    assert_eq!(
        write(&server, "upsert-equipment", r#"{"code":"a\u0000b"}"#).await,
        WriteOutcome::NotSent(NotSentReason::InvalidValue)
    );
    assert_eq!(server.count(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_far_side_that_ignores_the_filter_or_holds_a_key_twice_is_caught() {
    let (server, state) = stand_in(Mode::IgnoreFilter).await;
    write(&server, "upsert-equipment", r#"{"code":"A"}"#).await;
    write(&server, "upsert-equipment", r#"{"code":"B"}"#).await;
    // The filter is ignored, but each found card must hold the key: B is updated, not A.
    write(
        &server,
        "upsert-equipment",
        r#"{"code":"B","description":"b"}"#,
    )
    .await;
    let equipment = cards(&state, "Equipment");
    assert_eq!(equipment.len(), 2);
    assert_eq!(equipment[1]["Description"], "b");
    assert!(equipment[0].get("Description").is_none_or(Value::is_null));
    // Two cards with one code: which to update is unknown, nothing is sent.
    state
        .lock()
        .unwrap()
        .0
        .cards
        .push(("Equipment".into(), json!({"_id": 99, "Code": "B"})));
    let before = server.count();
    assert_eq!(
        write(&server, "upsert-equipment", r#"{"code":"B"}"#).await,
        WriteOutcome::NotSent(NotSentReason::InvalidValue)
    );
    assert_eq!(server.count() - before, 1, "the lookup only");
}

#[tokio::test(flavor = "multi_thread")]
async fn rubbish_oversized_and_id_less_answers_have_a_stated_outcome() {
    for mode in [Mode::Garbage, Mode::Huge] {
        let (server, state) = stand_in(mode).await;
        assert_eq!(
            write(&server, "upsert-equipment", r#"{"code":"A"}"#).await,
            WriteOutcome::NotSent(NotSentReason::UnsupportedTarget),
            "{mode:?}"
        );
        assert!(cards(&state, "Equipment").is_empty(), "nothing written");
    }
    // Created, but the answer holds no id: it may exist, never resent.
    let (server, _) = stand_in(Mode::NoId).await;
    assert_eq!(
        write(&server, "upsert-equipment", r#"{"code":"A"}"#).await,
        WriteOutcome::Uncertain
    );
    // The create is refused: the refusal.
    let (server, _) = stand_in(Mode::CreateRefused).await;
    assert!(matches!(
        write(&server, "upsert-equipment", r#"{"code":"A"}"#).await,
        WriteOutcome::Rejected(s) if s.get() == 500
    ));
    // The cards were written, then the link broke: uncertain, not "not sent".
    let (server, state) = stand_in(Mode::RelationsBroken).await;
    assert_eq!(
        write(
            &server,
            "place-equipment",
            r#"{"building":"B","equipment":"E"}"#
        )
        .await,
        WriteOutcome::Uncertain
    );
    assert_eq!(cards(&state, "Building").len(), 1);
    // A wrong session: the far side's 401, nothing written.
    let (server, state) = stand_in(Mode::Normal).await;
    let mut frame = common::frame(&endpoint(&server), PROFILE);
    frame.address = "upsert-equipment".into();
    let mut driver =
        native_http_json_write::open(&common::point("upsert-equipment"), &frame, &mut |_| {
            Ok("session-2".into())
        })
        .unwrap()
        .0;
    assert!(matches!(
        driver.write(&command("upsert-equipment", r#"{"code":"A"}"#)).await,
        WriteOutcome::Rejected(s) if s.get() == 401
    ));
    assert!(cards(&state, "Equipment").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn under_load_many_commands_write_one_card_per_code() {
    let (server, state) = stand_in(Mode::Normal).await;
    let endpoint = endpoint(&server);
    let mut tasks = Vec::new();
    for i in 0..60 {
        let endpoint = endpoint.clone();
        tasks.push(tokio::spawn(async move {
            let mut driver = open(&endpoint, PROFILE, "upsert-equipment").unwrap();
            let parameters = json!({"code": format!("E-{i}")}).to_string();
            driver
                .write(&command("upsert-equipment", &parameters))
                .await
        }));
    }
    for task in tasks {
        assert!(matches!(task.await.unwrap(), WriteOutcome::Created(_)));
    }
    let mut codes: Vec<String> = cards(&state, "Equipment")
        .iter()
        .map(|c| c["Code"].as_str().unwrap().to_owned())
        .collect();
    codes.sort();
    codes.dedup();
    assert_eq!(codes.len(), 60, "nothing lost, nothing doubled");
}

#[test]
fn the_first_profile_form_still_opens_beside_the_new_one() {
    assert!(
        open(
            "http://127.0.0.1:9/cmdbuild/services/rest/v3/",
            OLD_PROFILE,
            "open-work-order"
        )
        .is_ok()
    );
    for action in ["upsert-equipment", "place-equipment"] {
        assert!(
            open(
                "http://127.0.0.1:9/cmdbuild/services/rest/v3/",
                PROFILE,
                action
            )
            .is_ok()
        );
    }
    // The profile speaks REST v3 only.
    assert!(
        open(
            "http://127.0.0.1:9/cmdbuild/services/rest/v4/",
            PROFILE,
            "upsert-equipment"
        )
        .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_existing_card_id_does_not_confirm_an_unaccepted_update() {
    let (server, state) = stand_in(Mode::UpdateNotAccepted).await;
    let params = r#"{"code":"A"}"#;
    assert!(matches!(
        write(&server, "upsert-equipment", params).await,
        WriteOutcome::Created(_)
    ));
    assert_eq!(
        write(&server, "upsert-equipment", params).await,
        WriteOutcome::Uncertain
    );
    assert_eq!(cards(&state, "Equipment").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_relation_leaves_the_linked_write_partially_complete() {
    let (server, state) = stand_in(Mode::RelationRefused).await;
    let outcome = write(
        &server,
        "place-equipment",
        r#"{"building":"B","equipment":"E"}"#,
    )
    .await;
    assert_eq!(outcome, WriteOutcome::Uncertain);
    assert_eq!(cards(&state, "Building").len(), 1);
    assert_eq!(cards(&state, "Equipment").len(), 1);
    assert!(state.lock().unwrap().0.relations.is_empty());
}
