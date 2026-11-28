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
    name_parts: usize,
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
    // Any document whose items carry their own ids can name plant machines, whatever its kind.
    for (id, owner) in item_matches(kept, targets, name_parts) {
        links.insert(format!("item-machine:{}", serde_json::json!([id, owner])));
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

/// Letters and digits of a name, lower case: how two sources that punctuate differently are
/// compared (`=GAA3-5MAA1` and `gaa3` / `maa1`).
fn folded(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The pairs to propose between this document's items and the plant's machines. Each machine
/// in `targets` is `drawing-owner:<its path>` with its label. An item is paired with the one
/// machine of the same name (letter case aside); failing that, with the one machine whose own
/// path names, the last `name_parts` of them and in their order, are all written inside the
/// item's name. A pair is proposed only when it is the only candidate from both sides: an item
/// that could be two machines, or a machine two items could be, is left for a person.
/// `name_parts` of 0 proposes by the same name only.
fn item_matches<'a>(
    kept: &'a Kept,
    targets: &'a [(String, String)],
    name_parts: usize,
) -> Vec<(&'a str, &'a str)> {
    let owners: Vec<(&str, &str)> = targets
        .iter()
        .filter_map(|(key, label)| Some((key.strip_prefix("drawing-owner:")?, label.as_str())))
        .collect();
    let mut items = std::collections::BTreeMap::<String, Vec<(&str, &str)>>::new();
    for finding in &kept.findings {
        if matches!(finding.kind.as_str(), "machine" | "instrument")
            && let Some(item) = finding.item.as_deref()
        {
            items
                .entry(finding.subject.to_lowercase())
                .or_default()
                .push((item, finding.subject.as_str()));
        }
    }
    let written_inside = |subject: &str, owner: &str| {
        let parts: Vec<String> = owner.split('/').map(folded).collect();
        if name_parts == 0 || parts.len() < name_parts {
            return false;
        }
        let name = folded(subject);
        let mut rest = name.as_str();
        parts[parts.len() - name_parts..].iter().all(|part| {
            // A one-letter part is in almost any name: it decides nothing.
            part.chars().count() > 1
                && rest.find(part.as_str()).is_some_and(|at| {
                    rest = &rest[at + part.len()..];
                    true
                })
        })
    };
    let mut candidates = Vec::new();
    for ids in items.values() {
        let [(id, subject)] = ids.as_slice() else {
            continue;
        };
        let same: Vec<_> = owners
            .iter()
            .filter(|(_, label)| label.to_lowercase() == subject.to_lowercase())
            .collect();
        let found = if same.is_empty() {
            owners
                .iter()
                .filter(|(owner, _)| written_inside(subject, owner))
                .collect()
        } else {
            same.clone()
        };
        if let [(owner, _)] = found.as_slice() {
            candidates.push((*id, *owner, !same.is_empty()));
        }
    }
    // One machine, one item: the item of the same name before any whose name only holds it.
    let mut taken = std::collections::BTreeMap::<&str, [usize; 2]>::new();
    for (_, owner, same) in &candidates {
        taken.entry(owner).or_default()[usize::from(*same)] += 1;
    }
    candidates
        .into_iter()
        .filter(|(_, owner, same)| {
            let [held, named] = taken[owner];
            if *same {
                named == 1
            } else {
                named == 0 && held == 1
            }
        })
        .map(|(id, owner, _)| (id, owner))
        .collect()
}

/// One thing a document names as its own: a source element with an identifier and a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item<'a> {
    /// The source's identifier for it within the document version.
    pub id: &'a str,
    /// Its name as the source wrote it.
    pub name: &'a str,
    /// The source's own word for what it is (empty when it gives none).
    pub word: &'a str,
    /// The reader whose words these are.
    pub reader: &'a str,
}

/// A document's items in source order, each identifier once, and the identifiers the document
/// uses for more than one item (which one is meant is unknown, so none of them is an item).
pub fn items(kept: &Kept) -> (Vec<Item<'_>>, BTreeSet<&str>) {
    let mut seen = BTreeSet::new();
    let mut ambiguous = BTreeSet::new();
    let mut found = Vec::new();
    for finding in &kept.findings {
        if matches!(finding.kind.as_str(), "machine" | "instrument")
            && let Some(id) = finding.item.as_deref().filter(|id| !id.is_empty())
        {
            if seen.insert(id) {
                found.push(Item {
                    id,
                    name: &finding.subject,
                    word: &finding.value,
                    reader: &finding.how,
                });
            } else {
                ambiguous.insert(id);
            }
        }
    }
    found.retain(|item| !ambiguous.contains(item.id));
    (found, ambiguous)
}

/// Machine paths explicitly accepted for unique source items in this document version.
/// Source labels are suggestions during review; only sealed item links resolve here.
pub fn confirmed_item_owners(kept: &Kept) -> std::collections::BTreeMap<String, String> {
    let mut owners = std::collections::BTreeMap::new();
    if !kept.decision.as_ref().is_some_and(|decision| decision.0) {
        return owners;
    }
    let ids: BTreeSet<&str> = items(kept).0.into_iter().map(|item| item.id).collect();
    let mut ambiguous = BTreeSet::new();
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
                    item: None,
                    other_item: None,
                    status: None,
                    frame: None,
                    position: None,
                    relation: None,
                    name: None,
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
            proposed(doc, targets, None, 20, 0)
                .into_iter()
                .filter(|s| s.starts_with("item-machine:"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            proposed_ids(&drawing, std::slice::from_ref(&owner)),
            [r#"item-machine:["feed","area/t-10"]"#]
        );
        // The same item in any other kind of document is matched the same way: what a
        // document is does not decide whether its items are machines of the plant.
        for kind in [Kind::Drawing, Kind::Pid, Kind::Plc] {
            let mut other = drawing.clone();
            other.kind = kind;
            assert_eq!(
                proposed_ids(&other, std::slice::from_ref(&owner)),
                [r#"item-machine:["feed","area/t-10"]"#],
                "{kind:?}"
            );
        }
        let duplicate = ("drawing-owner:other/t-10".into(), "T-10".into());
        assert!(proposed_ids(&drawing, &[owner.clone(), duplicate]).is_empty());
        let mut other = drawing.findings[0].clone();
        other.subject = "t-10".into();
        other.item = Some("other".into());
        drawing.findings.push(other);
        assert!(proposed_ids(&drawing, &[owner]).is_empty());
    }
    #[test]
    fn an_item_is_paired_with_the_machine_whose_place_and_name_its_name_holds() {
        let named = |subjects: &[&str]| {
            let mut doc = kept("plan.xml", Kind::Pid, subjects);
            for (i, f) in doc.findings.iter_mut().enumerate() {
                f.item = Some(format!("i{i}"));
            }
            doc
        };
        let owner = |path: &str| {
            (
                format!("drawing-owner:{path}"),
                path.rsplit('/').next().unwrap().to_owned(),
            )
        };
        let plant = [
            owner("works/hall3/pm1"),
            owner("works/hall3/pm2"),
            owner("works/yard/fp1"),
        ];
        let pairs = |doc: &Kept, parts: usize| {
            item_matches(doc, &plant, parts)
                .into_iter()
                .map(|(id, owner)| (id.to_owned(), owner.to_owned()))
                .collect::<Vec<_>>()
        };
        // Another source punctuates differently and adds a number between place and machine.
        let doc = named(&["=HALL3-7PM1", "=HALL3-7PM2", "=YARD-FILTER"]);
        assert_eq!(
            pairs(&doc, 2),
            [
                ("i0".to_owned(), "works/hall3/pm1".to_owned()),
                ("i1".to_owned(), "works/hall3/pm2".to_owned()),
            ]
        );
        // An item of the machine's own name is its pair before one whose name only holds it.
        assert_eq!(
            pairs(&named(&["=HALL3-7PM1", "PM1"]), 2),
            [("i1".to_owned(), "works/hall3/pm1".to_owned())]
        );
        // The machine's name alone, with no place, pairs nothing at two parts ...
        assert!(pairs(&named(&["PM1-SPARE"]), 2).is_empty());
        // ... and by the same name only when the setting is 0.
        assert!(pairs(&doc, 0).is_empty());
        assert_eq!(
            pairs(&named(&["pm1"]), 0),
            [("i0".to_owned(), "works/hall3/pm1".to_owned())]
        );
        // The parts must come in the plant's order; the reverse names something else.
        assert!(pairs(&named(&["PM1-HALL3"]), 2).is_empty());
        // Two items that could be one machine, or one item that could be two, pair nothing.
        assert!(pairs(&named(&["HALL3-PM1-A", "HALL3-PM1-B"]), 2).is_empty());
        let twins = [owner("works/hall3/pm1"), owner("east/hall3/pm1")];
        assert!(item_matches(&named(&["HALL3-PM1"]), &twins, 2).is_empty());
        // More parts asked for than a path has, and names that fold to nothing, pair nothing.
        assert!(pairs(&named(&["=HALL3-7PM1"]), 9).is_empty());
        assert!(pairs(&named(&["---", ""]), 2).is_empty());
        // A plant of many machines stays linear in items times machines, within the caller's cap.
        let big: Vec<_> = (0..2000)
            .map(|n| owner(&format!("works/hall{n}/pm{n}")))
            .collect();
        let many: Vec<String> = (0..2000).map(|n| format!("=HALL{n}-X-PM{n}")).collect();
        let doc = named(&many.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(item_matches(&doc, &big, 2).len() <= 2000);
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
            proposed(&sheet, &targets(), None, 32, 0),
            vec!["kind:datasheet", "machine:P-101"]
        );
        let named = kept("P-102 manual.pdf", Kind::Datasheet, &[]);
        assert_eq!(
            proposed(&named, &targets(), None, 32, 0),
            vec!["kind:datasheet", "machine:P-102"]
        );
        let area = kept("Pumping station layout.pdf", Kind::Pid, &[]);
        assert_eq!(
            proposed(&area, &targets(), None, 32, 0),
            vec!["area:Pumping station", "kind:pid"]
        );
        let from_page = kept("notes.txt", Kind::Logbook, &[]);
        assert_eq!(
            proposed(&from_page, &targets(), Some("machine:P-102"), 32, 0),
            vec!["kind:logbook", "machine:P-102"]
        );
        // An unknown place is no hint; a one-letter label never matches by chance.
        assert_eq!(
            proposed(&from_page, &targets(), Some("machine:Z-9"), 32, 0),
            vec!["kind:logbook"]
        );
        // Links it already has are not proposed again; the cap holds.
        let mut linked = sheet.clone();
        linked.links = vec!["kind:datasheet".into()];
        assert_eq!(
            proposed(&linked, &targets(), None, 32, 0),
            vec!["machine:P-101"]
        );
        assert_eq!(proposed(&sheet, &targets(), None, 1, 0).len(), 1);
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
