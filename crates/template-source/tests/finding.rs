//! Keep this beside the copied package: a simulated loopback network found through the
//! installed package, with the shared asking rules. Replace only the device simulator.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_config::finding::{Range, Setting, Signature};
use kyubi_core::{
    adapter_capabilities::SourceDefinition,
    finding::Finder,
    installed_sources::{InstalledConnection, SourcePolicy},
};
use kyubi_source_process::{conformance, finding};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use tokio::net::TcpListener;

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn device(
    address: &str,
    version: &str,
    slow_ms: u64,
    announce: Option<std::net::SocketAddr>,
) -> tokio::task::JoinHandle<Result<(), String>> {
    let listener = TcpListener::bind(address).await.unwrap();
    tokio::spawn(template_source::simulate_device(
        listener,
        version.to_owned(),
        template_source::Device { slow_ms, announce },
    ))
}

#[tokio::test(flavor = "multi_thread")]
async fn simulated_network_found_by_listening_and_approved_asking_only() {
    let directory = tempfile::tempdir().unwrap();
    let (ask, heard) = (free_port(), free_port());
    let data = include_str!("../../../connectors/template-source/finding.toml")
        .replace("ask_port = 47901", &format!("ask_port = {ask}"))
        .replace("127.0.0.1:47902", &format!("127.0.0.1:{heard}"));
    let candidate = directory.path().join("candidate");
    kyubi_config::packages::qualification::native_candidate_with_data(
        &candidate,
        std::path::Path::new(env!("CARGO_BIN_EXE_template-source")),
        template_source::manifest,
        &[("finding.toml", &data)],
    )
    .unwrap();
    let installation =
        conformance::install_candidate(&directory.path().join("state"), &candidate).unwrap();
    let version = template_source::policy().unwrap().fixture_version;
    let normal = device(&format!("127.0.0.2:{ask}"), &version, 0, None).await;
    let slow = device(&format!("127.0.0.3:{ask}"), &version, 600, None).await;
    let announcer = device(
        &format!("127.0.0.5:{ask}"),
        &version,
        0,
        Some(format!("127.0.0.1:{heard}").parse().unwrap()),
    )
    .await;
    // A fragile device on the never-ask list: it only counts who knocks.
    let fragile = TcpListener::bind(format!("127.0.0.4:{ask}")).await.unwrap();
    let knocks = Arc::new(AtomicUsize::new(0));
    let counted = knocks.clone();
    let fragile = tokio::spawn(async move {
        while fragile.accept().await.is_ok() {
            counted.fetch_add(1, Ordering::SeqCst);
        }
    });

    let policy = kyubi_config::bootstrap_policy().unwrap();
    let mut settings = installation.package.manifest.setup.initial_draft().unwrap();
    settings
        .values
        .insert("endpoint".into(), format!("127.0.0.7:{ask}"));
    let definition = SourceDefinition {
        connection: InstalledConnection {
            id: "line2".into(),
            adapter: installation.package.manifest.id.clone(),
            version: installation.package.manifest.version.clone(),
            digest: installation.package.digest.clone(),
            runtime: None,
            resource: kyubi_core::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: vec![template_source::channel().unwrap()],
            policy: toml::from_str::<SourcePolicy>(kyubi_config::installed_sources::DEFAULTS)
                .unwrap(),
        },
        runtime_profile: None,
        security: policy.security,
    };
    let factory = conformance::installed_factory(
        installation.state.clone(),
        kyubi_core::EdgeId::new("finding-fixture").unwrap(),
        policy,
    );
    let mut reader = factory.finder(&definition).await.unwrap();
    let declared = reader.declare().await.unwrap();
    assert!(declared.ask.unwrap().how.contains(&ask.to_string()));

    let heard_now = finding::listen(&mut reader, 1500, 16).await.unwrap();
    assert_eq!(
        heard_now
            .iter()
            .map(|a| a.address.to_string())
            .collect::<Vec<_>>(),
        ["127.0.0.5"]
    );

    let rules: kyubi_config::finding::Policy =
        toml::from_str(kyubi_config::finding::DEFAULTS).unwrap();
    let ann = Signature {
        by: "Ann".into(),
        at_ms: 1,
    };
    let mut setting = Setting::default();
    let range = Range::parse("127.0.0.2-127.0.0.4").unwrap();
    let digest = setting.review(&rules, range, 1000, 900).unwrap();
    setting
        .approve(&rules, (range, 1000, 900), &digest, ann.clone())
        .unwrap();
    setting
        .never_add(
            &rules,
            Range::parse("127.0.0.4").unwrap(),
            "fragile".into(),
            ann,
        )
        .unwrap();
    let setting = Mutex::new(setting);
    let path = directory.path().join("questions.jsonl");
    let mut journal = finding::Journal::open(&path, rules.document_bytes).unwrap();
    let mut events = Vec::new();
    let summary = finding::ask(
        "line2",
        &mut || setting.lock().unwrap().gate(&rules),
        &mut reader,
        &mut journal,
        &|| 0,
        &mut |event| events.push(event.clone()),
    )
    .await
    .unwrap();
    assert_eq!(summary.questions, 2);
    let answered: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            finding::Event::Asked {
                answer: Some(answer),
                ..
            } => Some((answer.address.to_string(), answer.fits.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(answered.len(), 2, "{events:?}");
    assert_eq!(answered[0].0, "127.0.0.2");
    assert_eq!(answered[1].0, "127.0.0.3");
    assert!(answered[0].1.contains("which this reader accepts"));
    assert!(matches!(&events[2], finding::Event::Skipped { entry, .. } if entry == "127.0.0.4"));
    assert_eq!(
        knocks.load(Ordering::SeqCst),
        0,
        "a never-ask device was asked"
    );
    assert_eq!(
        finding::records(&path, rules.document_bytes).unwrap().len(),
        4
    );
    for task in [normal, slow, announcer] {
        task.abort();
    }
    fragile.abort();
}
