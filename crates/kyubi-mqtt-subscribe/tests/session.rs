//! Session guarantees shared by the subscribe-in packages.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use bytes::BytesMut;
use kyubi_mqtt_subscribe::{Endpoint, Failure, Subscription, broker};
use rumqttc::{ConnAck, ConnectReturnCode, Packet, Publish, QoS, SubAck, SubscribeReasonCode};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::Instant,
};

fn endpoint(port: u16, login: Option<(&str, &str)>) -> Endpoint {
    Endpoint {
        host: "127.0.0.1".into(),
        port,
        client_id: "session-test".into(),
        keep_alive: Duration::from_secs(30),
        login: login.map(|(u, p)| (u.into(), p.into())),
        max_packet_bytes: 65536,
        connect_timeout: Duration::from_secs(5),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_credentials_are_an_authentication_failure() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(broker::serve(
        listener,
        broker::Options {
            max_packet_bytes: 65536,
            queue: 16,
            login: Some(("fixture".into(), "right".into())),
        },
    ));
    let filters = ["plant/#".to_owned()];
    let refused = Subscription::open(&endpoint(port, Some(("fixture", "wrong"))), &filters).await;
    assert_eq!(refused.err(), Some(Failure::Authentication));
    assert!(
        Subscription::open(&endpoint(port, Some(("fixture", "right"))), &filters)
            .await
            .is_ok()
    );
    server.abort();
}

async fn packet(socket: &mut tokio::net::TcpStream, buffer: &mut BytesMut) -> Option<Packet> {
    loop {
        if let Ok(packet) = Packet::read(buffer, 65536) {
            return Some(packet);
        }
        if socket.read_buf(buffer).await.ok()? == 0 {
            return None;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_acknowledged_even_when_a_broker_sends_qos_1() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    // A misbehaving broker: grants and sends QoS 1 although QoS 0 was asked.
    let broker = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = BytesMut::new();
        let mut out = BytesMut::new();
        assert!(matches!(
            packet(&mut socket, &mut buffer).await,
            Some(Packet::Connect(_))
        ));
        Packet::ConnAck(ConnAck::new(ConnectReturnCode::Success, false))
            .write(&mut out, 65536)
            .unwrap();
        socket.write_all(&out).await.unwrap();
        out.clear();
        let Some(Packet::Subscribe(subscribe)) = packet(&mut socket, &mut buffer).await else {
            panic!("subscribe expected");
        };
        assert!(subscribe.filters.iter().all(|f| f.qos == QoS::AtMostOnce));
        Packet::SubAck(SubAck::new(
            subscribe.pkid,
            vec![SubscribeReasonCode::Success(QoS::AtLeastOnce)],
        ))
        .write(&mut out, 65536)
        .unwrap();
        let mut publish = Publish::new("plant/a", QoS::AtLeastOnce, b"1".to_vec());
        publish.pkid = 7;
        Packet::Publish(publish).write(&mut out, 65536).unwrap();
        socket.write_all(&out).await.unwrap();
        let deadline = Instant::now() + Duration::from_millis(500);
        let mut seen = Vec::new();
        while let Ok(Some(packet)) =
            tokio::time::timeout_at(deadline, packet(&mut socket, &mut buffer)).await
        {
            seen.push(packet);
        }
        seen
    });
    let mut subscription = Subscription::open(&endpoint(port, None), &["plant/#".into()])
        .await
        .unwrap();
    let received = subscription
        .next(Instant::now() + Duration::from_secs(2))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(received.payload.as_ref(), b"1");
    let _ = subscription
        .next(Instant::now() + Duration::from_millis(600))
        .await;
    let seen = broker.await.unwrap();
    assert!(
        !seen
            .iter()
            .any(|p| matches!(p, Packet::PubAck(_) | Packet::PubRec(_))),
        "the package acknowledged a message: {seen:?}"
    );
}
