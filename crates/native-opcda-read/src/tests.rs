//! The OPC DA source over a fake server (the COM transport needs Windows and a server).
#![allow(clippy::unwrap_used)]
use super::*;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Fake {
    items: BTreeMap<String, Item>,
    refuse: Option<u32>,
    calls: Arc<Mutex<Vec<usize>>>,
}

impl Server for Fake {
    fn browse(&mut self, limit: usize) -> Result<Vec<String>, u32> {
        Ok(self.items.keys().take(limit).cloned().collect())
    }
    fn read(&mut self, ids: &[String]) -> Result<Vec<Result<Item, u32>>, u32> {
        if let Some(hr) = self.refuse {
            return Err(hr);
        }
        self.calls.lock().unwrap().push(ids.len());
        Ok(ids
            .iter()
            .map(|i| self.items.get(i).cloned().ok_or(0xC004_0007))
            .collect())
    }
}

fn server() -> (Fake, Arc<Mutex<Vec<usize>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut f = Fake {
        calls: calls.clone(),
        ..Default::default()
    };
    let at = 133_000_000_000_000_000u64; // a FILETIME in 2022
    f.items.insert(
        "Plant.Tank1.Level".into(),
        Item {
            value: DaValue::F32(3.5),
            quality: 0xC0,
            time_ms: filetime_ms(at),
        },
    );
    f.items.insert(
        "Plant.Pump1.Run".into(),
        Item {
            value: DaValue::Bool(true),
            quality: 0x40 | 0x10,
            time_ms: None,
        },
    );
    f.items.insert(
        "Plant.Count".into(),
        Item {
            value: DaValue::Signed(3, -12),
            quality: 0x08,
            time_ms: None,
        },
    );
    f.items.insert(
        "Plant.Name".into(),
        Item {
            value: DaValue::Text("EXAMPLE".into()),
            quality: 0xC0,
            time_ms: None,
        },
    );
    (f, calls)
}

fn channel(address: &str) -> WireChannel {
    DOCUMENTS
        .channel(address, Point::parse(address).unwrap().encoding())
        .unwrap()
}

#[test]
fn points_values_quality_and_time() {
    assert_eq!(
        Point::parse("A.B.C:R4").unwrap(),
        Point {
            item: "A.B.C".into(),
            vt: 4
        }
    );
    assert_eq!(
        Point::parse("Ch1:Dev1.Tag:UI2").unwrap().item,
        "Ch1:Dev1.Tag",
        "the last colon names the type"
    );
    for bad in [":R4", "A", "A:FLOAT", "A\u{0}:R4"] {
        assert!(Point::parse(bad).is_err(), "{bad:?}");
    }
    assert_eq!(DaValue::F32(1.5).typed(4), Some(Typed::F32(1.5)));
    assert_eq!(
        DaValue::F32(1.5).typed(5),
        None,
        "a type other than the point's"
    );
    assert_eq!(
        DaValue::Signed(2, 70_000).typed(2),
        None,
        "out of range for I2"
    );
    assert_eq!(DaValue::Unsigned(19, 7).typed(19), Some(Typed::U32(7)));
    assert_eq!(
        (quality(0xC0), quality(0x40 | 0x14), quality(0x08)),
        (1, 2, 3)
    );
    assert_eq!(
        filetime_ms(116_444_736_000_000_000),
        Some(0),
        "1970 in FILETIME"
    );
    assert_eq!(filetime_ms(0), None);
    assert!(dcom_words(0x8007_0005).contains("dcomcnfg"));
    assert!(dcom_words(0x8007_06BA).contains("TCP 135"));
    assert!(dcom_words(0x8004_0154).contains("registered"));
}

#[tokio::test(flavor = "multi_thread")]
async fn items_are_read_with_quality_time_and_types_from_the_worker() {
    let (fake, calls) = server();
    let mut peer = Peer::with(move || Ok(Box::new(fake) as Box<dyn Server>)).unwrap();
    let selected: Vec<WireChannel> = [
        "Plant.Tank1.Level:R4",
        "Plant.Pump1.Run:BOOL",
        "Plant.Count:I4",
        "Plant.Name:STRING",
    ]
    .iter()
    .map(|a| channel(a))
    .collect();
    let events = peer.poll(&selected).await.unwrap();
    let samples: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            WireEvent::Reading { sample, .. } => Some(sample.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(samples.len(), 4);
    assert_eq!(
        samples[0].payload,
        kyubi_clr::seal::seal(&Typed::F32(3.5))
            .1
            .as_bytes()
            .to_vec()
    );
    assert_eq!(
        (samples[0].quality, samples[0].source_time_ms.is_some()),
        (Some(1), true)
    );
    assert_eq!(
        (samples[1].quality, samples[1].status),
        (Some(2), Some(0x50)),
        "uncertain, its bits kept"
    );
    assert_eq!(samples[2].quality, Some(3));
    assert_eq!(samples[3].payload, b"EXAMPLE");
    assert_eq!(*calls.lock().unwrap(), [4], "one read call for four items");
    // Browse lists every item with its type from one read.
    let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    s.values
        .insert("server".into(), "EXAMPLE.OPC.Server.1".into());
    s.values
        .insert("points".into(), "[\"Plant.Count:I4\"]".into());
    peer.browse(&s).await.unwrap();
    let names = peer.names();
    let found: BTreeMap<&str, &str> = names
        .iter()
        .map(|n| {
            (
                n.channel.address.as_str(),
                n.properties["opcda.type"].as_str(),
            )
        })
        .collect();
    assert_eq!(found["Plant.Tank1.Level:R4"], "R4");
    assert_eq!(found["Plant.Name:STRING"], "STRING");
    assert_eq!(
        names
            .iter()
            .find(|n| n.name == "Plant.Tank1.Level")
            .unwrap()
            .path,
        ["Plant", "Tank1"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn refusals_are_explained_and_a_wrong_type_or_unknown_item_stops_the_poll() {
    let (mut fake, _) = server();
    fake.refuse = Some(0x8007_0005);
    let peer = Peer::with(move || Ok(Box::new(fake) as Box<dyn Server>)).unwrap();
    let points = [Point::parse("Plant.Count:I4").unwrap()];
    assert_eq!(
        peer.read_points(&points).await.unwrap_err(),
        SourceFailure::Authentication
    );
    let (fake, _) = server();
    let mut peer = Peer::with(move || Ok(Box::new(fake) as Box<dyn Server>)).unwrap();
    assert_eq!(
        peer.poll(&[channel("Plant.Count:R8")]).await.unwrap_err(),
        SourceFailure::Configuration
    );
    assert_eq!(
        peer.poll(&[channel("Nowhere:R8")]).await.unwrap_err(),
        SourceFailure::Configuration
    );
    // A server that cannot be made (not registered, unreachable): said, not retried here.
    assert_eq!(
        Peer::with(|| Err(0x8007_06BA)).unwrap_err(),
        SourceFailure::Unreachable
    );
    assert_eq!(
        Peer::with(|| Err(0x8004_0154)).unwrap_err(),
        SourceFailure::Configuration
    );
}

#[cfg(not(windows))]
#[tokio::test(flavor = "multi_thread")]
async fn elsewhere_than_windows_it_says_so_and_reads_nothing() {
    let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    s.values.insert("points".into(), "[\"A:R4\"]".into());
    assert_eq!(
        Peer::open(&s, &CredentialValues::default())
            .await
            .unwrap_err(),
        SourceFailure::Unsupported
    );
}
