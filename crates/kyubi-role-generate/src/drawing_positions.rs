use anyhow::{Context, Result, ensure};
use kyubi_documents::{
    DocumentRecord, Documents, DrawingFrame, DrawingPosition, Finding, side::Kept,
};
use kyubi_generator::views::{DrawingPoint, Views};
use std::borrow::Cow;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

fn points<'a>(
    drawing: &Kept,
    positions: impl Iterator<Item = &'a Finding>,
    bindings: &BTreeMap<&str, &str>,
    result: &mut BTreeMap<String, Option<DrawingPoint>>,
) {
    let mut frames = drawing.findings.iter().filter(|f| f.kind == "frame");
    let Some(frame) = frames.next() else { return };
    if frames.next().is_some() {
        return;
    }
    let Some(geometry) = frame.frame.as_deref().map(Cow::Borrowed).or_else(|| {
        serde_json::from_str::<DrawingFrame>(&frame.value)
            .ok()
            .map(Cow::Owned)
    }) else {
        return;
    };
    let [left, bottom, right, top] = geometry.bounds.map(i128::from);
    if left >= right || bottom >= top {
        return;
    }
    for position in positions {
        let Some(owner) = position.item.as_deref().and_then(|id| bindings.get(id)) else {
            continue;
        };
        let Some(point) = position.position.as_deref().map(|p| p.point).or_else(|| {
            serde_json::from_str::<DrawingPosition>(&position.value)
                .ok()
                .map(|p| p.point)
        }) else {
            continue;
        };
        let [x, y] = point.map(i128::from);
        if !(left..=right).contains(&x) || !(bottom..=top).contains(&y) {
            continue;
        }
        let y = match geometry.y_grows.as_str() {
            "up" => top - y,
            "down" => y - bottom,
            _ => continue,
        };
        let point = DrawingPoint {
            frame: (drawing.version.clone(), frame.subject.clone()),
            offset: [x - left, y],
            size: [right - left, top - bottom],
        };
        result
            .entry((*owner).to_owned())
            .and_modify(|old| {
                if old.as_ref() != Some(&point) {
                    *old = None;
                }
            })
            .or_insert(Some(point));
    }
}

/// The machine path an item of a version stands for: the machine a person matched it to, or
/// the place it was declared at.
fn item_owners(documents: &Documents) -> BTreeMap<&str, BTreeMap<&str, String>> {
    let mut declared = BTreeMap::<&str, BTreeMap<&str, String>>::new();
    for declaration in documents.declared() {
        declared
            .entry(declaration.version.as_str())
            .or_default()
            .insert(
                declaration.item.as_str(),
                kyubi_documents::declared::owner(&declaration.place),
            );
    }
    declared
}

/// Where the machines are drawn: from every confirmed document that files a frame and
/// positions, whatever it is, for the items a person matched to a machine and the items it
/// declared alike.
pub(super) fn project(documents: &Documents, model: &mut Views) {
    let owners: BTreeSet<_> = model.machines.iter().map(|m| m.id.as_str()).collect();
    let declared = item_owners(documents);
    let mut result = BTreeMap::new();
    for (version, _) in documents.versions() {
        let Some(doc) = documents.get(&version) else {
            continue;
        };
        if !doc.decision.as_ref().is_some_and(|d| d.0) {
            continue;
        }
        let confirmed = kyubi_documents::filing::confirmed_item_owners(doc);
        let bindings = confirmed
            .iter()
            .map(|(id, owner)| (id.as_str(), owner.as_str()))
            .chain(
                declared
                    .get(version.as_str())
                    .into_iter()
                    .flatten()
                    .map(|(id, owner)| (*id, owner.as_str())),
            )
            .filter(|(_, owner)| owners.contains(owner))
            .collect::<BTreeMap<_, _>>();
        if bindings.is_empty() {
            continue;
        }
        points(
            doc,
            kyubi_documents::filing::positions(doc),
            &bindings,
            &mut result,
        );
        for drawing in documents.paired_drawings(doc) {
            if let Some(join) = kyubi_documents::filing::drawing_positions(doc, drawing) {
                points(drawing, join.resolved.into_iter(), &bindings, &mut result);
            }
        }
    }
    model.drawing_points = result
        .into_iter()
        .filter_map(|(owner, point)| Some((owner, point?)))
        .collect();
}

/// The site's documents as its documents log holds them; none when it has no such log.
pub(super) fn read(config: &Path) -> Result<Option<Documents>> {
    let dir = kyubi_collector::state::dir(config).join("documents-log");
    if !dir.join(kyubi_wal::names::MANIFEST_FILE).try_exists()? {
        return Ok(None);
    }
    let settings = kyubi_documents::Settings::for_config(config).map_err(anyhow::Error::msg)?;
    let owners: kyubi_core::KindOwners = Arc::new(kyubi_documents::owners());
    let reader = kyubi_collector::log_view::open_with_policy(
        &dir,
        kyubi_collector::settings::effective(config)?.storage,
        &owners,
    )?;
    let Some(head) = reader.durable_head()? else {
        return Ok(None);
    };
    let page = kyubi_core::Limit::new(
        u32::try_from(settings.findings)
            .unwrap_or(u32::MAX)
            .min(kyubi_core::Limit::MAX),
    )?;
    let mut documents = Documents::new(&settings);
    let mut after = None;
    while after != Some(head.id()) {
        let rows = reader.rows_since_blocking(after, page)?;
        ensure!(
            !rows.is_empty(),
            "document log ended before its captured head"
        );
        for envelope in rows {
            if let Some(record) = envelope.open::<DocumentRecord>() {
                documents.take(
                    record
                        .map_err(|e| anyhow::anyhow!("{e:?}"))
                        .context("invalid sealed document record")?,
                );
            }
            after = Some(envelope.id());
            if after == Some(head.id()) {
                break;
            }
        }
    }
    Ok(Some(documents))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kyubi_documents::Kind;
    use kyubi_generator::views::{Machine, Site};

    #[test]
    fn confirmed_item_and_filed_pair_are_both_required_for_external_positions() {
        for legacy in [false, true] {
            check_external_positions(legacy);
        }
    }

    fn check_external_positions(legacy: bool) {
        let settings = kyubi_documents::Settings::shipped().unwrap();
        let mut docs = Documents::new(&settings);
        let model_xml = b"<PlantModel><Equipment ID='asset-a' TagName='Tank'/></PlantModel>";
        let drawing_xml=b"<PlantModel><Drawing ID='sheet'><Extent><Min X='0' Y='0'/><Max X='100' Y='80'/></Extent></Drawing><Equipment ID='asset-a' TagName='different'><Position><Location X='12' Y='22'/></Position></Equipment></PlantModel>";
        for (name, xml) in [
            ("model.xml", model_xml.as_slice()),
            ("drawing.xml", drawing_xml.as_slice()),
        ] {
            for mut record in docs.keep(name, Kind::Dexpi, xml, &settings, 1).unwrap() {
                if let DocumentRecord::DocumentEvidence { finding, .. } = &mut record {
                    if legacy {
                        finding.frame = None;
                        finding.position = None;
                    } else if finding.frame.is_some() || finding.position.is_some() {
                        finding.value = "source annotation".into();
                    }
                }
                docs.take(record);
            }
        }
        let model = kyubi_documents::version(model_xml);
        let drawing = kyubi_documents::version(drawing_xml);
        let mut views = Views::new(
            Site {
                id: "site".into(),
                name: "Site".into(),
            },
            Vec::new(),
            Vec::new(),
        );
        views.machines.push(Machine {
            id: "area/asset".into(),
            name: "asset".into(),
            levels: vec!["area".into(), "asset".into()],
            flat: "area_asset".into(),
            xid: "M1".into(),
            kind: None,
            signals: vec![],
        });
        docs.take(DocumentRecord::DocumentDecision {
            version: model.clone(),
            by: "engineer".into(),
            confirmed: true,
            findings: 1,
            at_ms: 2,
        });
        docs.take(DocumentRecord::DocumentLinked {
            version: model.clone(),
            to: format!(
                "item-machine:{}",
                serde_json::json!(["asset-a", "area/asset"])
            ),
            by: "engineer".into(),
            at_ms: 2,
        });
        project(&docs, &mut views);
        assert!(views.drawing_points.is_empty());
        docs.take(DocumentRecord::DocumentLinked {
            version: drawing.clone(),
            to: format!("document:{model}"),
            by: "engineer".into(),
            at_ms: 3,
        });
        project(&docs, &mut views);
        let point = &views.drawing_points["area/asset"];
        assert_eq!(point.offset, [12000, 58000]);
        assert_eq!(point.size, [100000, 80000]);
        assert_eq!(point.frame, (drawing, "sheet".into()));
    }

    /// A made-up drawing declares its items; each is drawn where the drawing puts it, with no
    /// machine matched and no second document, and nothing asks what kind of file it was.
    #[test]
    fn a_declared_item_is_drawn_where_its_own_confirmed_document_puts_it() {
        struct Flat;
        impl kyubi_documents::declared::Placing for Flat {
            fn place(&self, group: &str, item: &str) -> Result<Vec<(String, String)>, String> {
                Ok(vec![
                    ("area".into(), group.to_lowercase()),
                    ("machine".into(), item.to_lowercase()),
                ])
            }
            fn concept(&self, _: &str, _: &str) -> Option<u32> {
                None
            }
            fn measured(&self, _: &str) -> bool {
                false
            }
        }
        let settings = kyubi_documents::Settings::shipped().unwrap();
        let hall = include_bytes!("../../../testdata/documents/filter-hall.dexpi.xml");
        let mut docs = Documents::new(&settings);
        for record in docs.keep("hall", Kind::Dexpi, hall, &settings, 1).unwrap() {
            docs.take(record);
        }
        let version = kyubi_documents::version(hall);
        let mut views = Views::new(
            Site {
                id: "site".into(),
                name: "Site".into(),
            },
            Vec::new(),
            Vec::new(),
        );
        // Read and not confirmed: nothing is declared and nothing is drawn.
        let limits = settings.declared().unwrap();
        assert!(
            docs.reconcile(&limits, &Flat, "engineer", 2)
                .records
                .is_empty()
        );
        project(&docs, &mut views);
        assert!(views.drawing_points.is_empty());
        docs.take(DocumentRecord::DocumentDecision {
            version: version.clone(),
            by: "engineer".into(),
            confirmed: true,
            findings: 0,
            at_ms: 2,
        });
        for record in docs.reconcile(&limits, &Flat, "engineer", 2).records {
            docs.take(record);
        }
        let declared: Vec<_> = docs
            .declared()
            .map(|d| (d.place.iter().map(|(_, s)| s.clone()).collect(), None))
            .collect();
        assert_eq!(declared.len(), 24);
        let mut views = views.with_declared(declared);
        assert_eq!(views.machines.len(), 24);
        assert!(views.machines.iter().all(|m| m.signals.is_empty()));
        project(&docs, &mut views);
        // The 18 items the drawing gives a position; the 6 it does not place are not drawn.
        assert_eq!(views.drawing_points.len(), 18);
        let point = &views.drawing_points["hall/t-301"];
        assert_eq!(point.frame, (version.clone(), "sheet-1".into()));
        assert_eq!((point.offset, point.size), ([6000, 50000], [120000, 60000]));
        // Withdrawn: the declarations close and the points go with them.
        docs.take(DocumentRecord::DocumentDecision {
            version,
            by: "engineer".into(),
            confirmed: false,
            findings: 0,
            at_ms: 3,
        });
        for record in docs.reconcile(&limits, &Flat, "engineer", 3).records {
            docs.take(record);
        }
        project(&docs, &mut views);
        assert!(views.drawing_points.is_empty());
    }
}
