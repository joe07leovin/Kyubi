//! Installed package qualification against a local websocket service.
use anyhow::Result;
use kyubi_http_common::package::Source;
use std::path::Path;

#[tokio::test(flavor = "multi_thread")]
async fn installed_contract() -> Result<()> {
    use std::time::Duration;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = format!("http://{}/", listener.local_addr()?);
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            tokio::task::spawn_blocking(move || -> Result<()> {
                let stream = socket.into_std()?;
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(Duration::from_secs(3)))?;
                stream.set_write_timeout(Some(Duration::from_secs(1)))?;
                let mut socket = tungstenite::accept(stream)?;
                socket.read()?;
                for n in 0_u64.. {
                    socket.send(tungstenite::Message::text(
                        serde_json::json!({"key":"room","value":n}).to_string(),
                    ))?;
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(())
            });
        }
    });
    let examples =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-websocket/example");
    let profile = examples.join("site.json");
    let case = toml::from_str(include_str!(
        "../../../connectors/native-websocket/example/qualification.toml"
    ))?;
    kyubi_source_conformance::conformance::qualify_endpoint(
        Path::new(env!("CARGO_BIN_EXE_native-websocket")),
        |p, h, b| native_websocket::Peer::documents().manifest(p, h, b),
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
