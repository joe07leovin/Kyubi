//! Filing: where an uploaded or found document belongs. A folder is a view over sealed links
//! (`machine:P-101`, `area:Pumping`, `kind:datasheet`), so filing is proposing links. The engine
//! proposes them from the document's kind, the model's places and machines its findings or its
//! name mention, and where it was uploaded from; a person confirms them in one click with the
//! document's findings (the context review and apply), and only then are they sealed.
use crate::Kind;
use crate::side::Kept;
use std::collections::BTreeSet;

/// The kind a file most likely is, from its name and first bytes, when nobody said: a PLC
/// program export (a PLC profile's XML root or extension) is a program, other XML is a DEXPI
/// drawing, a PDF named like a P&ID is a drawing and any other PDF a datasheet, plain
/// text is a logbook. `None`: the readers have nothing for it.
pub fn guess_kind(name: &str, bytes: &[u8]) -> Option<Kind> {
    match crate::Settings::shipped() {
        Ok(settings) => guess_kind_with(name, bytes, &settings),
        Err(_) => guess_legacy(name, bytes),
    }
}

/// The same content recognition using the site's captured format profiles.
/// A site's empty profile set is honoured; a source never picks a vendor by filename.
pub fn guess_kind_with(name: &str, bytes: &[u8], settings: &crate::Settings) -> Option<Kind> {
    if crate::engineering::recognizes(bytes, settings) {
        return Some(Kind::Engineering);
    }
    guess_legacy(name, bytes)
}

fn guess_legacy(name: &str, bytes: &[u8]) -> Option<Kind> {
    let lower = name.to_ascii_lowercase();
    let head = &bytes[..bytes.len().min(64)];
    let pdf = head.starts_with(b"%PDF") || lower.ends_with(".pdf");
    if crate::plc::is_program(name, bytes) {
        return Some(Kind::Plc);
    }
    if lower.ends_with(".drawio") {
        return Some(Kind::Drawing);
    }
    if lower.ends_with(".svg") || lower.ends_with(".xml") {
        let text = std::str::from_utf8(bytes)
            .ok()?
            .trim_start_matches('\u{feff}');
        match crate::plc::root_name(text).as_deref() {
            Some("svg") if text.contains("http://www.w3.org/2000/svg") => {
                return Some(Kind::Drawing);
            }
            Some("mxfile" | "mxGraphModel") => return Some(Kind::Drawing),
            _ => {}
        }
    }
    if lower.ends_with(".xml") || head.windows(5).any(|w| w == b"<?xml") {
        return Some(Kind::Dexpi);
    }
    if pdf {
        let drawing = ["p&id", "pid", "p-id", "p_id", "pandid"]
            .iter()
            .any(|word| lower.contains(word));
        return Some(if drawing { Kind::Pid } else { Kind::Datasheet });
    }
    if [".xlsx", ".xls", ".ods"].iter().any(|e| lower.ends_with(e))
        && crate::workbook::is_workbook(bytes)
    {
        return Some(Kind::Registers);
    }
    if let Ok(t) = std::str::from_utf8(bytes)
        && [".csv", ".txt", ".tsv"].iter().any(|e| lower.ends_with(e))
        && crate::registers::is_map(t)
    {
        return Some(Kind::Registers);
    }
    if [".json", ".csv", ".txt", ".tsv"]
        .iter()
        .any(|e| lower.ends_with(e))
        && crate::scada::is_project(bytes)
    {
        return Some(Kind::Scada);
    }
    let text = [".txt", ".log", ".csv", ".md"]
        .iter()
        .any(|ext| lower.ends_with(ext));
    (text && std::str::from_utf8(bytes).is_ok()).then_some(Kind::Logbook)
}

/// Whether `label` names `token`: the same word, any case.
fn names(token: &str, label: &str) -> bool {
    token.eq_ignore_ascii_case(label)
}

/// The links to propose for `kept`: its kind; every place or machine of the model (`targets`:
/// link and label) a finding is about or its name mentions; where it was uploaded from, when
/// that is a place of the model. Links it already has are not proposed again. At most `cap`.
pub fn proposed(
    kept: &Kept,
    targets: &[(String, String)],
    from: Option<&str>,
    cap: usize,
) -> Vec<String> {
    let mut links = BTreeSet::new();
    links.insert(format!("kind:{}", kept.kind.as_str()));
    if let Some(from) = from
        && !from.starts_with("drawing-owner:")
        && targets.iter().any(|(to, _)| to == from)
    {
        links.insert(from.to_owned());
    }
    let name = kept.name.to_ascii_lowercase();
    let tokens: Vec<&str> = kept
        .name
        .split([' ', '_', '.', '/', '(', ')', ','])
        .filter(|t| !t.is_empty())
        .collect();
    if kept.findings.iter().any(|finding| finding.item.is_some()) {
        let mut candidates = std::collections::BTreeMap::<_, Vec<_>>::new();
        for (key, label) in targets {
            if let Some(owner) = key.strip_prefix("drawing-owner:") {
                candidates
                    .entry(label.to_ascii_lowercase())
                    .or_default()
                    .push(owner);
            }
        }
        let mut items = std::collections::BTreeMap::<_, Vec<_>>::new();
        for finding in &kept.findings {
            if matches!(finding.kind.as_str(), "machine" | "instrument")
                && let Some(item) = finding.item.as_deref()
            {
                items
                    .entry(finding.subject.to_ascii_lowercase())
                    .or_default()
                    .push(item);
            }
        }
        for (label, ids) in items {
            if let [id] = ids.as_slice()
                && let Some([owner]) = candidates.get(&label).map(Vec::as_slice)
            {
                links.insert(format!("item-machine:{}", serde_json::json!([id, owner])));
            }
        }
    }
    for (to, label) in targets {
        if to.starts_with("drawing-owner:") || label.chars().count() < 2 {
            continue;
        }
        let in_findings = kept
            .findings
            .iter()
            .any(|f| names(&f.subject, label) || names(&f.value, label));
        let in_name = if label.contains(' ') {
            name.contains(&label.to_ascii_lowercase())
        } else {
            tokens.iter().any(|t| names(t, label))
        };
        if in_findings || in_name {
            links.insert(to.clone());
        }
    }
    links
        .into_iter()
        .filter(|l| !kept.links.contains(l))
        .take(cap)
        .collect()
}

/// Machine paths explicitly accepted for unique source items in this document version.
/// Source labels are suggestions during review; only sealed item links resolve here.
pub fn confirmed_item_owners(kept: &Kept) -> std::collections::BTreeMap<String, String> {
    let mut owners = std::collections::BTreeMap::new();
    if !kept.decision.as_ref().is_some_and(|decision| decision.0) {
        return owners;
    }
    let mut ids = BTreeSet::new();
    let mut ambiguous = BTreeSet::new();
    for finding in &kept.findings {
        if matches!(finding.kind.as_str(), "machine" | "instrument")
            && let Some(id) = finding.item.as_deref()
            && !ids.insert(id)
        {
            ambiguous.insert(id.to_owned());
        }
    }
    for link in &kept.links {
        if let Some(value) = link.strip_prefix("item-machine:")
            && let Ok([id, owner]) = serde_json::from_str::<[String; 2]>(value)
            && ids.contains(id.as_str())
            && let Some(previous) = owners.insert(id.clone(), owner.clone())
            && previous != owner
        {
            ambiguous.insert(id);
        }
    }
    owners.retain(|id, _| !ambiguous.contains(id));
    owners
}

/// The item positions recorded by a drawing, including legacy text-encoded geometry.
pub fn positions(drawing: &Kept) -> impl Iterator<Item = &crate::Finding> {
    drawing.findings.iter().filter(|f| f.kind == "position")
}
/// Position findings in the drawing whose own source ID occurs in the paired model.
pub struct DrawingPositions<'a> {
    /// Matched drawing findings, in source order.
    pub resolved: Vec<&'a crate::Finding>,
    /// Unmatched or ambiguous drawing findings, including ones without a source ID.
    pub unresolved: Vec<&'a crate::Finding>,
}

/// Resolve positions only across an explicit sealed filing link between these versions.
pub fn drawing_positions<'a>(model: &Kept, drawing: &'a Kept) -> Option<DrawingPositions<'a>> {
    if model.version == drawing.version
        || !(drawing
            .links
            .contains(&format!("document:{}", model.version))
            || model
                .links
                .contains(&format!("document:{}", drawing.version)))
    {
        return None;
    }
    let mut items = BTreeSet::new();
    let mut ambiguous = BTreeSet::new();
    for finding in &model.findings {
        if matches!(finding.kind.as_str(), "machine" | "instrument")
            && let Some(id) = finding.item.as_deref().filter(|id| !id.is_empty())
            && !items.insert(id)
        {
            ambiguous.insert(id);
        }
    }
    let (resolved, unresolved) = positions(drawing).partition(|f| {
        f.item
            .as_deref()
            .is_some_and(|id| items.contains(id) && !ambiguous.contains(id))
    });
    Some(DrawingPositions {
        resolved,
        unresolved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Finding, Sure};

    fn kept(name: &str, kind: Kind, subjects: &[&str]) -> Kept {
        Kept {
            name: name.into(),
            kind,
            version: "ab".repeat(32),
            pages: 1,
            bytes: 10,
            at_ms: 0,
            findings: subjects
                .iter()
                .map(|s| Finding {
                    relationship: None,
                    item: None,
                    other_item: None,
                    status: None,
                    frame: None,
                    position: None,
                    kind: "machine".into(),
                    subject: (*s).into(),
                    value: String::new(),
                    page: 1,
                    place: String::new(),
                    sure: Sure::High,
                    how: "rules".into(),
                })
                .collect(),
            decision: None,
            links: vec![],
        }
    }

    #[test]
    fn case_normalized_filing_proposals_require_one_subject_and_one_owner() {
        let mut drawing = kept("loop.xml", Kind::Dexpi, &["T-10"]);
        drawing.findings[0].item = Some("feed".into());
        let owner = ("drawing-owner:area/t-10".into(), "t-10".into());
        let proposed_ids = |doc: &Kept, targets: &[_]| {
            proposed(doc, targets, None, 20)
                .into_iter()
                .filter(|s| s.starts_with("item-machine:"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            proposed_ids(&drawing, std::slice::from_ref(&owner)),
            [r#"item-machine:["feed","area/t-10"]"#]
        );
        let duplicate = ("drawing-owner:other/t-10".into(), "T-10".into());
        assert!(proposed_ids(&drawing, &[owner.clone(), duplicate]).is_empty());
        let mut other = drawing.findings[0].clone();
        other.subject = "t-10".into();
        other.item = Some("other".into());
        drawing.findings.push(other);
        assert!(proposed_ids(&drawing, &[owner]).is_empty());
    }
    #[test]
    fn drawing_ids_require_the_specific_confirmed_pair() {
        let mut model = kept("model.xml", Kind::Dexpi, &["same tag", "same tag"]);
        model.findings[0].item = Some("A".into());
        model.findings[1].item = Some("B".into());
        let mut drawing = kept("plan", Kind::Pid, &["same tag", "same tag"]);
        drawing.version = "cd".repeat(32);
        for (f, id) in drawing.findings.iter_mut().zip(["B", "unknown"]) {
            f.kind = "position".into();
            f.item = Some(id.into());
        }
        assert!(drawing_positions(&model, &drawing).is_none());
        drawing.links.push(format!("document:{}", model.version));
        let joined = drawing_positions(&model, &drawing).expect("paired versions");
        assert_eq!(joined.resolved, vec![&drawing.findings[0]]);
        assert_eq!(joined.unresolved, vec![&drawing.findings[1]]);
        model.findings[0].item = Some("B".into());
        assert!(
            drawing_positions(&model, &drawing)
                .expect("paired versions")
                .resolved
                .is_empty()
        );
    }

    #[test]
    fn source_identified_engineering_items_use_the_same_explicit_binding_review() {
        let mut export = kept("example.aml", Kind::Engineering, &["D-1", "M-1"]);
        export.findings[0].item = Some("drive-1".into());
        export.findings[1].item = Some("motor-1".into());
        let targets = vec![
            ("drawing-owner:line/drive".into(), "D-1".into()),
            ("drawing-owner:line/motor".into(), "M-1".into()),
        ];
        let offered = proposed(&export, &targets, None, 32);
        assert_eq!(
            offered
                .iter()
                .filter(|s| s.starts_with("item-machine:"))
                .count(),
            2
        );
        export.links = offered;
        assert!(
            confirmed_item_owners(&export).is_empty(),
            "proposals are not bindings"
        );
        export.decision = Some((true, "engineer".into(), 1));
        let owners = confirmed_item_owners(&export);
        assert_eq!(
            owners.get("drive-1").map(String::as_str),
            Some("line/drive")
        );
        assert_eq!(
            owners.get("motor-1").map(String::as_str),
            Some("line/motor")
        );
        let duplicate = ("drawing-owner:other/drive".into(), "D-1".into());
        export.links.clear();
        assert!(
            !proposed(&export, &[targets[0].clone(), duplicate], None, 32)
                .iter()
                .any(|s| s.starts_with("item-machine:"))
        );
    }

    fn targets() -> Vec<(String, String)> {
        [
            ("machine:P-101", "P-101"),
            ("machine:P-102", "P-102"),
            ("area:Pumping station", "Pumping station"),
            ("machine:X", "X"),
        ]
        .iter()
        .map(|(a, b)| ((*a).into(), (*b).into()))
        .collect()
    }

    #[test]
    fn a_document_is_filed_where_its_findings_name_and_where_it_came_from() {
        let sheet = kept("pump datasheet.pdf", Kind::Datasheet, &["p-101"]);
        assert_eq!(
            proposed(&sheet, &targets(), None, 32),
            vec!["kind:datasheet", "machine:P-101"]
        );
        let named = kept("P-102 manual.pdf", Kind::Datasheet, &[]);
        assert_eq!(
            proposed(&named, &targets(), None, 32),
            vec!["kind:datasheet", "machine:P-102"]
        );
        let area = kept("Pumping station layout.pdf", Kind::Pid, &[]);
        assert_eq!(
            proposed(&area, &targets(), None, 32),
            vec!["area:Pumping station", "kind:pid"]
        );
        let from_page = kept("notes.txt", Kind::Logbook, &[]);
        assert_eq!(
            proposed(&from_page, &targets(), Some("machine:P-102"), 32),
            vec!["kind:logbook", "machine:P-102"]
        );
        // An unknown place is no hint; a one-letter label never matches by chance.
        assert_eq!(
            proposed(&from_page, &targets(), Some("machine:Z-9"), 32),
            vec!["kind:logbook"]
        );
        // Links it already has are not proposed again; the cap holds.
        let mut linked = sheet.clone();
        linked.links = vec!["kind:datasheet".into()];
        assert_eq!(
            proposed(&linked, &targets(), None, 32),
            vec!["machine:P-101"]
        );
        assert_eq!(proposed(&sheet, &targets(), None, 1).len(), 1);
    }

    #[test]
    fn the_kind_is_guessed_from_name_and_first_bytes() {
        assert_eq!(guess_kind("plant.xml", b"<?xml version"), Some(Kind::Dexpi));
        assert_eq!(guess_kind("P&ID 3.pdf", b"%PDF-1.7"), Some(Kind::Pid));
        assert_eq!(guess_kind("pump.pdf", b"%PDF-1.7"), Some(Kind::Datasheet));
        assert_eq!(
            guess_kind("shift log.txt", b"2026-11-21 P-101 tripped"),
            Some(Kind::Logbook)
        );
        assert_eq!(guess_kind("photo.jpg", b"\xff\xd8\xff"), None);
        // PLC program exports, by their XML root or extension.
        assert_eq!(guess_kind("main.st", b"PROGRAM EXAMPLE"), Some(Kind::Plc));
        assert_eq!(
            guess_kind("Line.L5X", b"<?xml version=\"1.0\"?><RSLogix5000Content/>"),
            Some(Kind::Plc)
        );
        assert_eq!(
            guess_kind(
                "p.xml",
                b"<project xmlns=\"http://www.plcopen.org/xml/tc6_0201\"/>"
            ),
            Some(Kind::Plc)
        );
        assert_eq!(guess_kind("FB_X.TcPOU", b"<TcPlcObject/>"), Some(Kind::Plc));
        assert_eq!(
            guess_kind(
                "hmi.svg",
                b"<svg><g inkscape:label=\"HMI:Page:Home\"/></svg>"
            ),
            Some(Kind::Plc)
        );
        assert_eq!(guess_kind("logo.svg", b"<svg/>"), None);
        assert_eq!(guess_kind("bad.txt", b"\xff\xfe\xfd"), None);
    }
}
