//! Ask the data's routes through the same router production serves, on the simulator.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::ask_tests::{app, call};
use serde_json::Value;

async fn run(app: &crate::Application, token: &str, sql: &str) -> Value {
    let body = serde_json::json!({ "sql": sql }).to_string();
    let (status, job) = call(app, "POST", "/v1/data/run", token, &body).await;
    assert_eq!(status, 200, "{job}");
    let id = serde_json::json!({ "id": job["id"] }).to_string();
    // The simulator answers at once; a real engine may still be running.
    for _ in 0..100 {
        let (status, answer) = call(app, "POST", "/v1/data/answer", token, &id).await;
        assert_eq!(status, 200, "{answer}");
        if answer["state"] != "running" {
            return answer;
        }
        tokio::task::yield_now().await;
    }
    panic!("no answer");
}

#[tokio::test]
async fn the_views_are_listed_and_a_query_answers_from_the_read_sides() {
    let app = app(false);
    let (status, views) = call(&app, "POST", "/v1/data/views", "OBSERVER_TOKEN", "{}").await;
    assert_eq!(status, 200, "{views}");
    let names: Vec<&str> = views["views"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"sources") && names.contains(&"readings"),
        "{names:?}"
    );
    // The view's words are listed; where its values come from is not.
    assert!(views["views"][0]["columns"][0].get("path").is_none());
    let answer = run(
        &app,
        "OBSERVER_TOKEN",
        "SELECT source, received FROM sources ORDER BY source",
    )
    .await;
    assert_eq!(answer["state"], "ready", "{answer}");
    assert_eq!(answer["columns"], serde_json::json!(["source", "received"]));
    assert_eq!(answer["rows"][0][0], "simulated-source");
    assert_eq!(answer["views"][0]["view"], "sources");
    assert_eq!(answer["digest"].as_str().unwrap().len(), 64);
    // Readings come in pages; every page is filled.
    let counted = run(&app, "OBSERVER_TOKEN", "SELECT count(*) FROM readings").await;
    assert_eq!(counted["rows"][0][0], 13, "{counted}");
}

#[tokio::test]
async fn sql_aimed_at_the_box_is_refused_through_rest_with_its_reason() {
    let app = app(false);
    for (sql, why) in [
        ("DROP TABLE sources", "only a SELECT"),
        ("PRAGMA table_info(sources)", "PRAGMA"),
        ("SELECT * FROM sqlite_master", "not one of the data views"),
        ("SELECT 1; SELECT 2", "one statement"),
        ("ATTACH DATABASE 'x' AS x", "ATTACH"),
    ] {
        let answer = run(&app, "OPERATOR_TOKEN", sql).await;
        assert_eq!(answer["state"], "refused", "{sql}");
        assert!(
            answer["refused"].as_str().unwrap().contains(why),
            "{sql}: {answer}"
        );
        assert!(answer["rows"].as_array().unwrap().is_empty());
    }
}

#[tokio::test]
async fn an_answer_is_its_caller_s_alone_and_bad_requests_are_refused() {
    let app = app(false);
    let body = serde_json::json!({ "sql": "SELECT 1" }).to_string();
    let (_, job) = call(&app, "POST", "/v1/data/run", "OPERATOR_TOKEN", &body).await;
    let id = serde_json::json!({ "id": job["id"] }).to_string();
    let (status, _) = call(&app, "POST", "/v1/data/answer", "OBSERVER_TOKEN", &id).await;
    assert_eq!(status, 404);
    for (method, path, body) in [
        ("GET", "/v1/data/run", ""),
        ("POST", "/v1/data/other", "{}"),
        ("POST", "/v1/data/run", r#"{"sql":"SELECT 1","extra":1}"#),
        ("POST", "/v1/data/run", r#"{"query":"SELECT 1"}"#),
    ] {
        let (status, _) = call(&app, method, path, "OPERATOR_TOKEN", body).await;
        assert!(status == 400 || status == 404, "{method} {path}: {status}");
    }
    // The simulator's model drafts one query; it is only shown.
    let (status, job) = call(
        &app,
        "POST",
        "/v1/data/ask/start",
        "OPERATOR_TOKEN",
        r#"{"sentence":"Which source received the most?"}"#,
    )
    .await;
    assert_eq!(status, 200, "{job}");
    let id = serde_json::json!({ "id": job["id"] }).to_string();
    let (status, draft) = call(&app, "POST", "/v1/data/ask/draft", "OPERATOR_TOKEN", &id).await;
    assert_eq!(status, 200);
    assert!(draft["text"].as_str().unwrap().starts_with("SELECT"));
}
