//! Real HTTP query paging and single-attempt mutation through the shared transport.
use anyhow::{Context, Result};
use kyubi_http_common::{
    package::Open,
    settings::HttpSettings,
    test_support::{Reply, TestServer},
};
use native_graphql::http::{HttpOperation, PageProfile, query};
use serde_json::{Value, json};
use std::path::Path;

#[tokio::test]
async fn cursor_is_a_variable_and_mutation_is_never_replayed() -> Result<()> {
    let server = TestServer::start(|request| {
        let Ok(payload) = serde_json::from_slice::<Value>(&request.body) else {
            return Reply::status(400);
        };
        if payload["operationName"] == "Set" {
            return Reply::Http(503, vec![("retry-after".into(), "0".into())], vec![]);
        }
        let first_page = payload["variables"]["cursor"].is_null();
        let cursor = first_page.then_some("opaque &/?");
        let data = json!({
            "data": {"readings": {
                "nodes": [{"key": "room", "value": if first_page { 1 } else { 2 }}],
                "pageInfo": {"hasNextPage": first_page, "endCursor": cursor}
            }}
        });
        Reply::ok("application/json", data.to_string())
    })
    .await;
    let policy = HttpSettings::from_toml(include_str!(
        "../../../../connectors/native-graphql/http.toml"
    ))?;
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../connectors/native-graphql/example/site.json");
    let open = Open::<Value>::load(
        &path,
        policy.limits.request_body_bytes,
        server.url("/"),
        policy,
        Default::default(),
    )
    .map_err(anyhow::Error::msg)?;
    let client = open.client()?;
    let op: HttpOperation = serde_json::from_value(open.site.transport["query"].clone())?;
    let pages: PageProfile = serde_json::from_value(open.site.transport["page"].clone())?;
    let mut values = vec![];
    query(&client, &op, &pages, &Default::default(), |data| {
        values.push(data["readings"]["nodes"][0]["value"].clone());
        Ok(())
    })
    .await?;
    assert_eq!(values, vec![json!(1), json!(2)]);
    let op: HttpOperation = serde_json::from_value(open.site.transport["mutation"].clone())?;
    let input = json!({"key":"room\") { other } #","value":19});
    assert!(
        op.mutation(&client, input.as_object().context("params")?)
            .await
            .is_err()
    );
    let seen = server.seen();
    assert_eq!(seen.len(), 3);
    assert_eq!(
        serde_json::from_slice::<Value>(&seen[1].body)?["variables"]["cursor"],
        "opaque &/?"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&seen[2].body)?["variables"],
        input
    );
    Ok(())
}
