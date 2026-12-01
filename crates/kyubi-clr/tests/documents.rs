//! The plant model as keyed documents (hole 60, B7): `Writer::documents` under the shipped
//! `context-documents` profile, laid out by the shipped publication layout. One document per
//! asset; what is not a context set is declared not sent; a layout or a set the documents cannot
//! hold is refused, never half written; a large set is written within the record bound and a set
//! over it is refused.
#![allow(clippy::unwrap_used)]
use kyubi_clr::output::{DocumentGroup, DocumentLayout};
use kyubi_clr::writer::Writer;
use kyubi_context_contract::context_rows::Snapshot;
use kyubi_core::{Chain, Envelope, Record};

const FORMAT: &str = "context-documents@1";
/// One document per asset under `kyubi/context/<log>/<asset>` (the MQTT addressing's rule).
const ADDRESSING: &str = r#"[readings]
escape = { keep = "A-Za-z0-9", other = "percent" }
[context]
each = "asset"
topic = [{ fixed = "kyubi" }, { fixed = "context" }, { part = "log" }, { part = "thing" }]
escape = { keep = "", other = "keep", refuse_chars = "+#\u0000", refuse = [""] }
"#;

/// The shipped publication layout's `[context]` section, as the writer takes it.
fn layout() -> DocumentLayout {
    let document: toml::Table =
        toml::from_str(include_str!("../../../config/publication-layout.toml")).unwrap();
    let context = &document["context"];
    DocumentLayout {
        root_group: context["root_group"].as_str().unwrap().to_owned(),
        groups: context["groups"]
            .as_table()
            .unwrap()
            .iter()
            .map(|(name, group)| {
                (
                    name.clone(),
                    group.clone().try_into::<DocumentGroup>().unwrap(),
                )
            })
            .collect(),
        keys: context["keys"].clone().try_into().unwrap(),
    }
}

fn writer(layout: DocumentLayout) -> Writer {
    let mut writer = Writer::shipped(FORMAT)
        .unwrap()
        .addressed(ADDRESSING, |_| None)
        .unwrap()
        .laid_out(layout)
        .unwrap();
    writer.open(kyubi_core::testing::sample_log());
    writer
}

fn sealed(snapshot: &Snapshot) -> Envelope {
    Chain::new(kyubi_core::testing::sample_log())
        .append(Record::of(snapshot).unwrap())
        .unwrap()
}

/// The fixture's set with `extra` more points on its first point's asset.
fn with_points(extra: usize) -> Snapshot {
    let mut snapshot = kyubi_context_contract::testing::snapshot("approved-a", 1000, "temperature");
    let point = snapshot
        .things
        .iter()
        .find(|t| t.entity == "point")
        .unwrap()
        .clone();
    for n in 0..extra {
        let mut more = point.clone();
        more.id = format!("point-{n}");
        snapshot.things.push(more);
    }
    snapshot.transition(None).unwrap();
    snapshot
}

#[test]
fn a_context_set_is_one_document_per_asset_and_nothing_else_is_a_document() {
    let w = writer(layout());
    let evidence = kyubi_context_contract::testing::evidence();
    let batch = w.documents(&evidence).unwrap();
    assert!(batch.refused.is_none(), "{:?}", batch.refused);
    // Two context sets of two assets each.
    assert_eq!(batch.items.len(), 4);
    for (_, m) in &batch.items {
        assert_eq!(m.topic()[..2], ["kyubi", "context"]);
        let body: serde_json::Value = serde_json::from_slice(m.bytes()).unwrap();
        assert_eq!(body["deleted"], false);
        assert_eq!(body["asset"]["id"], m.topic()[3]);
    }
    // Every reading is declared not sent, with the profile's words.
    assert!(batch.not_sent.iter().any(|n| n.kind == "RawPayload"));
}

#[test]
fn what_the_documents_cannot_hold_is_refused() {
    // No layout: no documents.
    let unlaid = Writer::shipped(FORMAT)
        .unwrap()
        .addressed(ADDRESSING, |_| None)
        .unwrap();
    let mut unlaid = unlaid;
    unlaid.open(kyubi_core::testing::sample_log());
    let set = sealed(&with_points(1));
    assert!(unlaid.documents(std::slice::from_ref(&set)).is_err());
    // A group the layout keeps single that holds two rows: the set is refused, not cut.
    let mut single = layout();
    single.groups.get_mut("points").unwrap().single = true;
    let batch = writer(single)
        .documents(std::slice::from_ref(&set))
        .unwrap();
    let (_, why) = batch.refused.unwrap();
    assert!(why.contains("single"), "{why}");
    assert!(batch.items.is_empty());
    // A layout that does not hold is never a writer.
    let mut broken = layout();
    broken.keys.remove("deleted");
    assert!(Writer::shipped(FORMAT).unwrap().laid_out(broken).is_err());
    // An asset identity no MQTT topic can hold is refused.
    let mut wild = with_points(0);
    let asset = wild
        .things
        .iter_mut()
        .find(|t| t.entity == "asset")
        .unwrap();
    let old = asset.id.clone();
    asset.id = "tank/+".into();
    for t in &mut wild.things {
        for v in t.fields.values_mut().flatten() {
            if *v == old {
                *v = "tank/+".into();
            }
        }
    }
    wild.current.clear();
    wild.transition(None).unwrap();
    let batch = writer(layout())
        .documents(std::slice::from_ref(&sealed(&wild)))
        .unwrap();
    assert!(batch.refused.is_some());
    // A profile that writes no field at all does not load.
    let text = kyubi_clr::writer::shipped_profile("context-documents").unwrap();
    let start = text.find("[[context_field]]").unwrap();
    let end = text.find("# Each row's metadata").unwrap();
    let empty = format!("{}{}", &text[..start], &text[end..]);
    let refused = Writer::load(&kyubi_clr::writer::shipped_formats().unwrap(), &empty)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("at least one field"), "{refused}");
}

#[test]
fn a_large_set_is_written_within_the_bound_and_one_over_it_is_refused() {
    let w = writer(layout());
    let large = sealed(&with_points(2_000));
    let batch = w.documents(std::slice::from_ref(&large)).unwrap();
    assert!(batch.refused.is_none(), "{:?}", batch.refused);
    let points: usize = batch
        .items
        .iter()
        .map(|(_, m)| {
            let body: serde_json::Value = serde_json::from_slice(m.bytes()).unwrap();
            body["points"].as_array().unwrap().len()
        })
        .sum();
    assert_eq!(points, 2_001);
    // Over the record bound (config/output-formats.toml): refused, never cut.
    let over = sealed(&with_points(20_000));
    let batch = w.documents(std::slice::from_ref(&over)).unwrap();
    let (_, why) = batch.refused.unwrap();
    assert!(why.contains("over the bound"), "{why}");
}
