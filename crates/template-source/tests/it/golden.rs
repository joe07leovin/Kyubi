//! What the template seals from its simulator, compared with the golden recorded before its
//! translation moved onto the shared core.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::{adapter_source::*, connection_setup::SetupDraft};
use kyubi_source_process::server::{Backend, RequestContext};
use tokio::net::TcpListener;

fn ctx() -> RequestContext {
    RequestContext {
        request_id: 1,
        reply_bytes: std::num::NonZeroUsize::new(65536).unwrap(),
    }
}

async fn session(out: &mut String, endpoint: &str, replay: bool, reads: usize) {
    let mut settings: SetupDraft = template_source::declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings.values.insert("endpoint".into(), endpoint.into());
    if replay {
        settings.values.insert("replay".into(), "true".into());
    }
    let mut native = template_source::Native::default();
    for op in [
        SourceOperation::Describe {},
        SourceOperation::Open {
            resume: None,
            connection: "golden".into(),
            purpose: SourcePurpose::Collect,
            settings,
            channels: vec![template_source::channel().unwrap()],
        },
    ] {
        *out += &format!("{:?}\n", native.handle(op, ctx()).await);
    }
    *out += &format!("peers {:?}\n", native.peer_versions());
    for _ in 0..reads {
        let result = native
            .handle(SourceOperation::Read { limit: 10 }, ctx())
            .await;
        *out += &format!("{result:?}\n");
        if let SourceResult::Positioned { token, .. } = result {
            *out += &format!(
                "{:?}\n",
                native
                    .handle(SourceOperation::SealedThrough { token }, ctx())
                    .await
            );
        }
    }
    *out += &format!(
        "{:?}\n",
        native
            .handle(
                SourceOperation::Browse {
                    cursor: None,
                    limit: 1
                },
                ctx()
            )
            .await
    );
    *out += &format!(
        "{:?}\n",
        native.handle(SourceOperation::Close {}, ctx()).await
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn simulator_runs_seal_what_the_golden_recorded() {
    let mut out = String::new();
    for replay in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = listener.local_addr().unwrap().to_string();
        let server = tokio::spawn(template_source::simulate(
            listener,
            template_source::policy().unwrap().fixture_version,
        ));
        out += &format!("run replay={replay}\n");
        session(&mut out, &endpoint, replay, 4).await;
        server.abort();
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden.txt");
    kyubi_clr::proof::golden(&path, &out).unwrap();
}

#[tokio::test]
async fn counter_layout_calls_the_shared_translation_contract() {
    use kyubi_clr::{
        profile::Wire,
        proof::{Case, contract},
    };
    use std::{io::Write, sync::Arc};
    let limits: kyubi_clr::Limits =
        serde_json::from_str(include_str!("../../../../config/translation/limits.json")).unwrap();
    let layouts = template_source::layouts().unwrap();
    let layout = layouts.get("counter").unwrap().clone();
    let language = Arc::new(layout.clone());
    let samples: Vec<Wire> = [1u64, u64::MAX, 0, 1 << 63]
        .iter()
        .map(|v| Wire {
            path: "counter".into(),
            bytes: v.to_be_bytes().to_vec(),
        })
        .collect();
    let source = kyubi_core::SourceChannel {
        device: kyubi_core::DeviceId::new("translation-reference").unwrap(),
        adapter: template_source::policy().unwrap().namespace,
        address: kyubi_core::ChannelAddress::new("counter").unwrap(),
        encoding: layout.encoding(),
    };
    let case = Case::from_profile(language, samples, source, limits).unwrap();
    let store = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::LogId::raw(
        kyubi_core::EdgeId::new("translation-reference").unwrap(),
    ));
    let mut file = tempfile::tempfile().unwrap();
    let measured = contract(store, case, |wire| {
        // The reader's step: parse the simulator's line, seal its value, store it durably.
        let line = serde_json::to_string(&wire.bytes).unwrap();
        let bytes: Vec<u8> = serde_json::from_str(&line).unwrap();
        file.write_all(&layout.payload("counter", &bytes).unwrap())
            .unwrap();
        file.sync_all().unwrap();
        Ok(())
    })
    .await
    .unwrap();
    let rating: toml::Value = toml::from_str(include_str!(
        "../../../../connectors/template-source/rating.toml"
    ))
    .unwrap();
    eprintln!(
        "template translation per message {:?} beside its rated {} values/s",
        measured.translation_per_message, rating["values_per_second"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn hostile_values_points_and_layouts_are_refused() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    // A peer whose value does not fit the point's layout: refused, never sealed.
    for reply in ["[1,2,3]", "[0,0,0,0,0,0,0,0,9]", "[]"] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = listener.local_addr().unwrap().to_string();
        let hello = format!(
            "{}\n",
            serde_json::to_string(&vec![
                kyubi_adapter_contract::adapter_versions::PeerVersion {
                    label: "Loopback fixture".into(),
                    version: Some(template_source::policy().unwrap().fixture_version),
                }
            ])
            .unwrap()
        );
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            write.write_all(hello.as_bytes()).await.unwrap();
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(_)) = lines.next_line().await {
                write
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .unwrap();
            }
        });
        let mut settings: SetupDraft = template_source::declaration()
            .unwrap()
            .initial_draft()
            .unwrap();
        settings.values.insert("endpoint".into(), endpoint);
        let mut native = template_source::Native::default();
        let opened = native
            .handle(
                SourceOperation::Open {
                    resume: None,
                    connection: "hostile".into(),
                    purpose: SourcePurpose::Collect,
                    settings,
                    channels: vec![template_source::channel().unwrap()],
                },
                ctx(),
            )
            .await;
        assert!(matches!(opened, SourceResult::Opened { .. }), "{opened:?}");
        let read = native
            .handle(SourceOperation::Read { limit: 1 }, ctx())
            .await;
        assert!(
            matches!(
                read,
                SourceResult::Failed {
                    reason: SourceFailure::Configuration
                }
            ),
            "{reply}: {read:?}"
        );
        server.abort();
    }
    // A point with no reviewed layout, or another encoding, is refused at open.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(template_source::simulate(
        listener,
        template_source::policy().unwrap().fixture_version,
    ));
    for (address, encoding) in [
        ("counter'; DROP TABLE x;--", "u64be"),
        ("../counter", "u64be"),
        ("counter", "f64be"),
    ] {
        let mut channel = template_source::channel().unwrap();
        channel.address = address.into();
        channel.encoding = encoding.into();
        let mut settings: SetupDraft = template_source::declaration()
            .unwrap()
            .initial_draft()
            .unwrap();
        settings.values.insert("endpoint".into(), endpoint.clone());
        let opened = template_source::Native::default()
            .handle(
                SourceOperation::Open {
                    resume: None,
                    connection: "hostile".into(),
                    purpose: SourcePurpose::Collect,
                    settings,
                    channels: vec![channel],
                },
                ctx(),
            )
            .await;
        assert!(
            matches!(
                opened,
                SourceResult::Failed {
                    reason: SourceFailure::Configuration
                }
            ),
            "{address}: {opened:?}"
        );
    }
    server.abort();
    // Hostile layout files are refused before any value is read.
    let text = include_str!("../../../../connectors/template-source/layouts.toml");
    let bytes = template_source::policy().unwrap().frame_bytes.get();
    let limits = kyubi_clr::Limits {
        document_bytes: bytes,
        message_bytes: bytes,
        depth: 1,
        fields: bytes,
        channels: bytes,
        text_bytes: bytes,
    };
    for hostile in [
        text.replace("bytes = 8", "bytes = 4"),
        text.replace("bytes = 8", "bytes = 0"),
        text.replace("u64be", "u64be; rm -rf /"),
        text.replace("order = \"big\"", "order = \"sideways\""),
        text.replace("order = \"big\"", "order = \"big\"\nrun = true"),
    ] {
        let parsed = toml::from_str::<kyubi_clr::layout::Document>(&hostile);
        assert!(
            parsed.is_err() || kyubi_clr::layout::Layouts::new(parsed.unwrap(), &limits).is_err(),
            "{hostile}"
        );
    }
}
