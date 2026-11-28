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
    for (to, label) in targets {
        if label.chars().count() < 2 {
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
