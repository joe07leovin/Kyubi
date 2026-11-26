//! Loopback peers exercise upgrade refusal, dropped connections and replayed subscriptions.
use anyhow::{Context, Result};
use kyubi_websocket_framing::{
    Event, Limits,
    subscription::{Changes, Session},
    upgrade::upgrade,
};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, accept};

#[test]
fn refused_upgrade_reports_status_only() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let peer = thread::spawn(move || -> Result<()> {
        let (mut peer, _) = listener.accept()?;
        let mut buf = [0; 1024];
        let _received = peer.read(&mut buf)?;
        peer.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 6\r\n\r\nsecret")?;
        Ok(())
    });
    let result = upgrade(
        TcpStream::connect(addr)?,
        format!("ws://{addr}"),
        &Limits {
            frame_bytes: 256,
            message_bytes: 512,
        },
    );
    assert_eq!(
        result
            .err()
            .context("upgrade unexpectedly succeeded")?
            .to_string(),
        "WebSocket upgrade refused with HTTP 401"
    );
    peer.join()
        .map_err(|_| anyhow::anyhow!("peer panicked"))??;
    Ok(())
}

#[test]
fn reconnect_resubscribes_and_suppresses_only_accepted_duplicates() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let peer = thread::spawn(move || -> Result<()> {
        for generation in 0..2 {
            let (tcp, _) = listener.accept()?;
            tcp.set_read_timeout(Some(Duration::from_secs(5)))?;
            let mut ws = accept(tcp)?;
            assert_eq!(ws.read()?.into_text()?.as_str(), r#"{"listen":"room"}"#);
            ws.send(Message::text("0"))?;
            if generation > 0 {
                ws.send(Message::text("1"))?;
            }
        }
        Ok(())
    });
    let mut changes = Changes::default();
    let mut values = Vec::new();
    for _ in 0..2 {
        let stream = TcpStream::connect(addr)?;
        stream.set_read_timeout(Some(Duration::from_millis(100)))?;
        let limits = Limits {
            frame_bytes: 256,
            message_bytes: 512,
        };
        let ws = upgrade(stream, format!("ws://{addr}"), &limits)?;
        let mut session = Session::subscribe(
            ws,
            &json!({"listen":"room"}),
            &limits,
            Duration::from_secs(1),
            Duration::from_secs(1),
            Instant::now(),
        )?;
        while let Ok(event) = session.poll() {
            if let Some(event) = event {
                changes.deliver(event, |event| {
                    if let Event::Json(value) = event {
                        values.push(value.clone());
                    }
                    Ok(())
                })?;
            }
        }
    }
    peer.join()
        .map_err(|_| anyhow::anyhow!("peer panicked"))??;
    assert_eq!(values, vec![json!(0), json!(1)]);
    Ok(())
}
