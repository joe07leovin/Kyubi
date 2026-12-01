//! Layout spelling is independent of confirmed context and transport identity: the documents
//! are the CLR writer's, laid out by the publication layout and addressed by the transport.
#![allow(clippy::unwrap_used)]
use kyubi_sink_context::publication::Layout;

/// The layout's documents as a writer of its format writes them, each context set addressed under
/// `root` (the transport's data), as (topic, body).
fn documents(
    layout: &Layout,
    root: &str,
    envelope: &kyubi_core::Envelope,
) -> Vec<(String, serde_json::Value)> {
    let addressing = format!(
        r#"[readings]
escape = {{ keep = "A-Za-z0-9", other = "percent" }}
[context]
each = "{}"
topic = [{{ fixed = "{root}" }}, {{ part = "log" }}, {{ part = "thing" }}]
escape = {{ keep = "", other = "keep", refuse_chars = "+#\u0000", refuse = [""] }}
"#,
        layout.groups[&layout.root_group].entity
    );
    let mut writer = kyubi_clr::writer::Writer::shipped(&layout.format)
        .unwrap()
        .addressed(&addressing, |_| None)
        .unwrap()
        .laid_out(layout.document())
        .unwrap();
    writer.open(kyubi_core::testing::sample_log());
    let batch = writer.documents(std::slice::from_ref(envelope)).unwrap();
    assert!(batch.refused.is_none(), "{:?}", batch.refused);
    batch
        .items
        .into_iter()
        .map(|(_, m)| {
            (
                m.topic().join("/"),
                serde_json::from_slice(m.bytes()).unwrap(),
            )
        })
        .collect()
}

#[test]
fn every_asset_has_one_stable_key_and_only_confirmed_rows() {
    let layout = Layout::load("layout.toml").unwrap();
    let rows = kyubi_context_contract::testing::evidence();
    let messages = documents(&layout, "kyubi/context", &rows[0]);
    assert_eq!(messages.len(), 2);
    let asset = messages
        .iter()
        .map(|(_, v)| v)
        .find(|v| v["points"].as_array().unwrap().len() == 1)
        .unwrap();
    assert_eq!(asset["points"][0]["fields"]["measure"], "temperature");
    assert!(asset["points"][0]["fields"]["sort"].is_null());
    let changed = documents(&layout, "kyubi/context", &rows[3]);
    assert_eq!(
        messages.iter().map(|m| &m.0).collect::<Vec<_>>(),
        changed.iter().map(|m| &m.0).collect::<Vec<_>>()
    );
    assert!(
        changed
            .iter()
            .any(|(_, body)| body["closed"].as_array().unwrap().len() == 1)
    );
    let mut renamed = layout.clone();
    for v in renamed.keys.values_mut() {
        *v = format!("company_{v}");
    }
    renamed.validate().unwrap();
    let changed = documents(&renamed, "company/context", &rows[0]);
    assert!(
        changed
            .iter()
            .all(|(topic, _)| topic.starts_with("company/context/"))
    );
    assert!(changed[0].1.get("company_asset").is_some());
    assert!(changed[0].1.get("asset").is_none());
}

/// A layout that cannot write its documents is refused before anything is sent.
#[test]
fn a_layout_that_does_not_hold_is_refused() {
    let layout = Layout::load("layout.toml").unwrap();
    let refused = |change: &dyn Fn(&mut Layout)| {
        let mut l = layout.clone();
        change(&mut l);
        l.validate().is_err()
    };
    assert!(refused(&|l| l.format = "context-documents".into()));
    assert!(refused(&|l| l.stream.clear()));
    assert!(refused(&|l| l.root_group = "nowhere".into()));
    assert!(refused(&|l| {
        let root = l.root_group.clone();
        l.groups.get_mut(&root).unwrap().single = false;
    }));
    assert!(refused(&|l| {
        l.keys.remove("deleted");
    }));
    assert!(refused(&|l| {
        l.keys.insert("deleted".into(), "closed".into());
    }));
    assert!(refused(&|l| {
        l.keys.insert("id".into(), "line\nbreak".into());
    }));
    // A format that is not shipped is no writer.
    let mut unknown = layout.clone();
    unknown.format = "no-such-format@1".into();
    assert!(kyubi_clr::writer::Writer::shipped(&unknown.format).is_err());
}

#[test]
fn layout_revision_replays_history_once_without_accumulating_positions() {
    use kyubi_adapter_contract::adapter_sink::PositionStore;
    let dir = tempfile::tempdir().unwrap();
    let store = kyubi_sink_process::FilePositions::new(dir.path().into());
    let log = kyubi_core::testing::sample_log();
    store.select_revision("destination", &log, "first").unwrap();
    store
        .save("destination", &log, kyubi_core::SeqId::new(5).unwrap())
        .unwrap();
    store.select_revision("destination", &log, "first").unwrap();
    assert_eq!(store.load("destination", &log).unwrap().unwrap().get(), 5);
    store
        .select_revision("destination", &log, "second")
        .unwrap();
    assert_eq!(store.load("destination", &log).unwrap(), None);
    store
        .save("destination", &log, kyubi_core::SeqId::new(5).unwrap())
        .unwrap();
    store
        .select_revision("destination", &log, "second")
        .unwrap();
    assert_eq!(store.load("destination", &log).unwrap().unwrap().get(), 5);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}
