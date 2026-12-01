//! Complete protocol exchange with a local WebSocket peer.
use anyhow::{Context, Result};
use kyubi_websocket_framing::Limits;
use native_graphql::{
    Operation, Subscription,
    socket::{Connection, Timing, Update},
};
use serde_json::{Map, Value, json};
use std::{
    net::{TcpListener, TcpStream},
    time::Duration,
};
use tungstenite::{
    Message,
    client::IntoClientRequest,
    handshake::server::{Callback, ErrorResponse, Request, Response},
};

struct Negotiate;
impl Callback for Negotiate {
    fn on_request(
        self,
        request: &Request,
        mut response: Response,
    ) -> std::result::Result<Response, ErrorResponse> {
        let protocol = request.headers()["sec-websocket-protocol"].clone();
        assert_eq!(protocol, "graphql-transport-ws");
        response
            .headers_mut()
            .insert("sec-websocket-protocol", protocol);
        Ok(response)
    }
}

#[test]
fn negotiates_then_subscribes_and_reports_the_interrupted_operation() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let peer = std::thread::spawn(move || -> Result<()> {
        let (stream, _) = listener.accept()?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut socket = tungstenite::accept_hdr(stream, Negotiate)?;
        let init: Value = serde_json::from_str(socket.read()?.to_text()?)?;
        assert_eq!(init["type"], "connection_init");
        socket.send(Message::text(r#"{"type":"connection_ack"}"#))?;
        let operation: Value = serde_json::from_str(socket.read()?.to_text()?)?;
        assert_eq!(operation["payload"]["variables"]["key"], "room");
        socket.send(Message::text(
            r#"{"type":"next","id":"s","payload":{"data":{"value":17}}}"#,
        ))?;
        Ok(())
    });
    let profile: Value = serde_json::from_slice(include_bytes!(
        "../../../../connectors/native-graphql/example/profile.json"
    ))?;
    let op: Operation = serde_json::from_value(profile["subscription"].clone())?;
    let mut variables = Map::new();
    variables.insert("key".into(), json!("room"));
    let start = Subscription::start("s".into(), &op, variables, Map::new())?;
    let stream = TcpStream::connect(addr)?;
    stream.set_read_timeout(Some(Duration::from_millis(100)))?;
    let timeout = Duration::from_secs(2);
    let mut connection = Connection::open(
        stream,
        format!("ws://{addr}").into_client_request()?,
        start,
        &Limits {
            frame_bytes: 8192,
            message_bytes: 8192,
        },
        &Timing {
            heartbeat: timeout,
            pong_timeout: timeout,
            ack_timeout: timeout,
        },
    )?;
    let mut values = vec![];
    while let Ok(update) = connection.poll() {
        match update {
            Update::Data(value) => values.push(value),
            Update::Complete => anyhow::bail!("unexpected completion"),
            Update::Pending => {}
        }
    }
    assert_eq!(values, vec![json!({"value":17})]);
    peer.join().ok().context("peer panicked")??;
    Ok(())
}
