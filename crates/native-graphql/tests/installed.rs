//! Installed package qualification against a local graphql service.
use anyhow::Result;
use kyubi_http_common::package::Source;
use std::path::Path;

#[tokio::test(flavor = "multi_thread")]
async fn installed_contract() -> Result<()> {
    let server=kyubi_http_common::test_support::TestServer::start(|_|kyubi_http_common::test_support::Reply::ok("application/json",br#"{"data":{"readings":{"nodes":[{"key":"room","value":17}],"pageInfo":{"hasNextPage":false,"endCursor":null}}}}"#.to_vec())).await;
    let endpoint = server.url("/");
    let examples =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-graphql/example");
    let profile = examples.join("site.json");
    let case = toml::from_str(include_str!(
        "../../../connectors/native-graphql/example/qualification.toml"
    ))?;
    kyubi_source_conformance::conformance::qualify_endpoint(
        Path::new(env!("CARGO_BIN_EXE_native-graphql")),
        |p, h, b| native_graphql::installed::Peer::documents().manifest(p, h, b),
        &case,
        [
            ("profile".into(), profile.to_string_lossy().into_owned()),
            ("endpoint".into(), endpoint),
        ]
        .into(),
        str::to_owned,
    )
    .await;
    Ok(())
}
