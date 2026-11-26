//! Against a real OPC DA server on Windows: set KYUBI_OPCDA_SERVER to its ProgID (a free
//! simulation server, never a plant's), KYUBI_OPCDA_ITEM to one of its items as `ItemID:TYPE`,
//! and KYUBI_OPCDA_HOST for another computer (DCOM). Without them the test says why it skips.
#![allow(clippy::unwrap_used)]

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_configured_server_is_browsed_and_read() {
    use kyubi_plant_source::Driver as _;
    let (Ok(server), Ok(item)) = (
        std::env::var("KYUBI_OPCDA_SERVER"),
        std::env::var("KYUBI_OPCDA_ITEM"),
    ) else {
        eprintln!(
            "skipped: set KYUBI_OPCDA_SERVER (a ProgID) and KYUBI_OPCDA_ITEM (ItemID:TYPE) to run against a real OPC DA server"
        );
        return;
    };
    let mut s = native_opcda_read::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    s.values.insert("server".into(), server);
    s.values.insert(
        "host".into(),
        std::env::var("KYUBI_OPCDA_HOST").unwrap_or_default(),
    );
    s.values
        .insert("points".into(), serde_json::to_string(&[&item]).unwrap());
    let channels = native_opcda_read::Peer::channels(&s).unwrap();
    let (mut peer, _) = native_opcda_read::Peer::open(&s, &Default::default())
        .await
        .unwrap();
    let browsed = peer.browse(&s).await.unwrap();
    assert!(!browsed.is_empty());
    let events = peer.poll(&channels).await.unwrap();
    assert_eq!(events.len(), 1, "{events:?}");
}

#[cfg(not(windows))]
#[test]
fn a_configured_server_is_browsed_and_read() {
    eprintln!("skipped: OPC DA is COM, which only Windows has");
}
