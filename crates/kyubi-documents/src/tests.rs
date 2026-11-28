#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_core::{Chain, EdgeId, LogId, Record};
use std::path::Path;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/documents")
            .join(name),
    )
    .unwrap()
}

fn settings() -> Settings {
    Settings::shipped().unwrap()
}

fn has(findings: &[Finding], kind: &str, subject: &str, value: &str) -> bool {
    findings
        .iter()
        .any(|f| f.kind == kind && f.subject == subject && f.value == value)
}

#[test]
fn duplicate_tags_keep_their_distinct_connection_endpoints() {
    let xml = br#"<PlantModel>
        <Equipment ID="a" TagName="P"><Nozzle ID="out"/></Equipment>
        <Equipment ID="b" TagName="P"><Nozzle ID="in"/></Equipment>
        <Connection FromID="out" ToID="in"/>
    </PlantModel>"#;
    let findings = dexpi::read(xml, &settings()).unwrap();
    let link = findings.iter().find(|f| f.kind == "connection").unwrap();
    assert_eq!((link.subject.as_str(), link.value.as_str()), ("P", "P"));
    assert_eq!(
        (link.item.as_deref(), link.other_item.as_deref()),
        (Some("a"), Some("b"))
    );
}

#[test]
fn repeated_unresolved_connections_count_toward_the_import_budget() {
    let mut limits = settings();
    limits.findings = 32;
    limits.xml_nodes = 20_000;
    let xml = format!(
        "<PlantModel>{}</PlantModel>",
        "<Connection FromID='unknown' ToID='unknown'/>".repeat(10_000)
    );
    limits.document_bytes = xml.len();
    assert!(
        dexpi::read(xml.as_bytes(), &limits)
            .unwrap_err()
            .to_string()
            .contains("more connections")
    );
}

#[test]
fn reconstructed_evidence_is_attached_to_its_own_item_or_connection() {
    let read = read(
        Kind::Dexpi,
        &fixture("reconstructed-loop.dexpi.xml"),
        &settings(),
    )
    .unwrap();
    let pairs = |place: &str| {
        read.findings
            .iter()
            .filter(|f| f.place == place && f.kind == "attribute")
            .map(|f| serde_json::from_str::<[String; 2]>(&f.value).unwrap())
            .collect::<Vec<_>>()
    };
    let inferred = read
        .findings
        .iter()
        .find(|f| f.kind == "connection" && f.value == "REVIEW-3")
        .unwrap();
    assert!(inferred.place.contains("edge-bc"));
    assert_eq!(inferred.status.as_deref(), Some("inferred"));
    assert_eq!(inferred.item.as_deref(), Some("pump-b"));
    assert_eq!(inferred.other_item.as_deref(), Some("valve-c"));
    assert_eq!(inferred.sure, Sure::High);
    assert!(read.findings.iter().any(|f| f.kind == "machine"
        && f.item.as_deref() == Some("valve-c")
        && f.status.as_deref() == Some("generated review identifier")));
    assert_eq!(
        pairs(&inferred.place),
        [
            ["Evidence", "Segment crosses the drawing boundary"],
            ["Status", "inferred"]
        ]
    );
    assert!(
        pairs("Equipment valve-c")
            .iter()
            .any(|pair| pair == &["TagStatus", "generated review identifier"])
    );
}

#[test]
fn branched_drawing_retains_the_return_and_instrument_attachment() {
    let findings = dexpi::read(&fixture("branched-return.dexpi.xml"), &settings()).unwrap();
    let endpoints = |kind| {
        findings
            .iter()
            .filter(|f| f.kind == kind)
            .map(|f| (f.item.as_deref().unwrap(), f.other_item.as_deref().unwrap()))
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        endpoints("connection"),
        [
            ("feed", "pump"),
            ("pump", "receiver"),
            ("pump", "recycle"),
            ("recycle", "feed"),
        ]
        .into_iter()
        .collect()
    );
    assert_eq!(
        endpoints("association"),
        [("level", "receiver")].into_iter().collect()
    );
    // A tie keeps the file's own word; this crate reads no meaning into it.
    let words = |kind: &str| {
        findings
            .iter()
            .filter(|f| f.kind == kind)
            .map(|f| f.relation.as_deref())
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(words("connection"), [Some("Connection")].into());
    assert_eq!(words("association"), [Some("is located in")].into());
    // An item's own name beside its tag is kept on the statement of what it is.
    let receiver = findings
        .iter()
        .find(|f| f.subject == "T-12" && f.value == "Tank")
        .unwrap();
    assert_eq!(receiver.name.as_deref(), Some("Receiver tank"));
    assert!(
        findings
            .iter()
            .filter(|f| f.subject != "T-12")
            .all(|f| f.name.is_none())
    );
    assert!(
        findings
            .iter()
            .all(|f| f.relation.is_none() == f.other_item.is_none() || f.kind == "on")
    );
    assert_eq!(
        findings
            .iter()
            .filter(|f| f.kind == "position" && f.item.is_some())
            .count(),
        5
    );
}

#[test]
fn inline_geometry_stays_with_the_identified_item() {
    let read = read(
        Kind::Dexpi,
        &fixture("reconstructed-loop.dexpi.xml"),
        &settings(),
    )
    .unwrap();
    let frame = read
        .findings
        .iter()
        .find(|f| f.kind == "frame" && f.subject == "DRAW-A")
        .unwrap();
    assert_eq!(
        serde_json::json!(frame.frame.as_deref().unwrap()),
        serde_json::json!({
            "unit":"Metre","y_grows":"up","bounds":[0,0,200000,100000]
        })
    );
    let position = read
        .findings
        .iter()
        .find(|f| f.kind == "position" && f.subject == "T-21")
        .unwrap();
    assert_eq!(
        serde_json::json!(position.position.as_deref().unwrap()),
        serde_json::json!({"point":[12000,34000],"extent":[8000,30000,16000,38000]})
    );
    assert!(
        read.findings
            .iter()
            .any(|f| f.kind == "position" && f.place == "Position vessel-a")
    );
    assert!(
        !read
            .findings
            .iter()
            .any(|f| f.subject == "P-22" && f.kind == "position")
    );
}

#[test]
fn dexpi_equipment_instruments_and_connections_become_strong_proposals() {
    let read = read(Kind::Dexpi, &fixture("pumping-a1.dexpi.xml"), &settings()).unwrap();
    let f = &read.findings;
    assert!(has(f, "machine", "P-101", "CentrifugalPump"));
    assert!(has(f, "machine", "T-100", "Tank"));
    assert!(has(f, "instrument", "FT-7", "FlowMeasurement"));
    // Pipes connect equipment through their nozzles.
    assert!(has(f, "connection", "T-100", "P-101"));
    assert!(has(f, "connection", "P-101", "V-12"));
    // An instrument associated with the pump sits on it.
    assert!(has(f, "association", "PT-4", "P-101"));
    assert!(f.iter().all(|x| x.sure == Sure::High && x.how == "dexpi"));
    let place = &f
        .iter()
        .find(|x| x.kind == "machine" && x.subject == "P-101")
        .unwrap()
        .place;
    assert_eq!(place, "Equipment EQ-P101");
}

#[test]
fn hostile_dexpi_is_refused_with_a_reason() {
    let deep = format!(
        "<PlantModel>{}{}</PlantModel>",
        "<a>".repeat(200),
        "</a>".repeat(200)
    );
    for (bytes, why) in [
        (b"<NotDexpi/>".to_vec(), "root"),
        (b"<PlantModel><Equipment></PlantModel>".to_vec(), "readable"),
        (vec![0xff, 0xfe, 0x00], "UTF-8"),
        (deep.into_bytes(), "readable"),
    ] {
        let refused = read(Kind::Dexpi, &bytes, &settings()).unwrap_err();
        assert!(refused.0.contains(why), "{refused}");
    }
}

#[test]
fn a_datasheet_pdf_gives_type_ranges_units_and_alarms_with_their_pages() {
    let pages = pdf::pages(&fixture("p101-datasheet.pdf"), &settings()).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(pages[0].text.contains("Tag: P-101"));
    let f = datasheet::rules(&pages);
    let on = |kind: &str, value: &str| {
        f.iter()
            .find(|x| x.kind == kind && x.value == value)
            .map(|x| x.page)
    };
    assert_eq!(on("type", "Centrifugal pump, end suction"), Some(1));
    assert_eq!(on("range", "flow 0 to 120 m3/h"), Some(1));
    assert_eq!(on("range", "speed 740 to 1480 rpm"), Some(2));
    assert_eq!(on("range", "temperature 0 to 90 °C"), Some(2));
    assert_eq!(on("alarm", "high temperature 80 °C"), Some(2));
    assert_eq!(on("alarm", "low flow 12 m3/h"), Some(2));
    assert!(f.iter().all(|x| x.subject == "P-101"));
}

struct Recorded(&'static str);

#[async_trait::async_trait]
impl kyubi_ask::Drafter for Recorded {
    fn name(&self) -> &str {
        "recorded"
    }
    async fn draft(
        &self,
        request: &kyubi_ask::Request<'_>,
        _: kyubi_ask::Partial<'_>,
    ) -> Result<kyubi_ask::Drafted, kyubi_ask::Failure> {
        // A recorded answer per page: page 1 states the type, page 2 an alarm; each also
        // carries one invented value that is not on the page.
        let text = if request.sentence.contains("Tag: P-101") {
            r#"{"findings":[{"kind":"type","value":"Centrifugal pump","quote":"Type: Centrifugal pump, end suction"},{"kind":"range","value":"flow 0 to 999 m3/h","quote":"Rated flow 0 to 999 m3/h"}]}"#
        } else {
            r#"{"findings":[{"kind":"alarm","value":"high temperature 80 °C","quote":"High temperature alarm at 80 °C"},{"kind":"alarm","value":"high vibration 7 mm/s","quote":"High vibration alarm at 7 mm/s"}]}"#
        };
        let _ = self.0;
        Ok(kyubi_ask::Drafted {
            text: text.into(),
            usage: kyubi_ask::Usage::default(),
        })
    }
}

#[tokio::test]
async fn ask_findings_are_kept_only_where_the_cited_page_says_them() {
    let pages = pdf::pages(&fixture("p101-datasheet.pdf"), &settings()).unwrap();
    let recorded = Recorded("datasheet");
    let limits = kyubi_ask::Limits {
        request_bytes: 65536,
        response_bytes: 65536,
        timeout_seconds: 5,
        retries: 0,
        cannot_chars: 240,
    };
    let f = datasheet::ask(&pages, &[&recorded], &limits).await.unwrap();
    assert!(has(&f, "type", "P-101", "Centrifugal pump"));
    assert!(has(&f, "alarm", "P-101", "high temperature 80 °C"));
    // Invented values are not on the page: dropped.
    assert!(
        !f.iter()
            .any(|x| x.value.contains("999") || x.value.contains("vibration"))
    );
    assert!(f.iter().all(|x| x.how == "ask" && x.sure == Sure::Medium));
    assert_eq!(f.iter().find(|x| x.kind == "alarm").unwrap().page, 2);
}

#[test]
fn logbook_lines_become_events_per_machine_with_their_line() {
    let f = read(Kind::Logbook, &fixture("logbook-a1.txt"), &settings())
        .unwrap()
        .findings;
    let events = |tag: &str| {
        f.iter()
            .filter(|x| x.kind == "event" && x.subject == tag)
            .count()
    };
    assert_eq!(events("P-101"), 4);
    assert_eq!(events("V-12"), 1);
    assert_eq!(events("VSD-1"), 1);
    let seal = f
        .iter()
        .find(|x| x.subject == "P-101" && x.value.contains("seal leaking"))
        .unwrap();
    assert_eq!(
        (seal.page, seal.place.as_str(), seal.sure),
        (3, "dated 2026-11-02 08:14", Sure::Medium)
    );
    let undated = f.iter().find(|x| x.subject == "FT-7").unwrap();
    assert_eq!(
        (undated.sure, undated.place.as_str()),
        (Sure::Low, "undated")
    );
    // A line without a tag is not an event.
    assert!(!f.iter().any(|x| x.value.contains("spare filters")));
}

#[test]
fn pid_text_layer_gives_tag_labels_with_page_and_position() {
    let f = read(Kind::Pid, &fixture("pid-210a.pdf"), &settings())
        .unwrap()
        .findings;
    let tags: Vec<&str> = f.iter().map(|x| x.subject.as_str()).collect();
    for tag in ["T-100", "P-101", "V-12", "FT-7", "VSD-1", "PT-4"] {
        assert!(tags.contains(&tag), "{tag} missing from {tags:?}");
    }
    let pump = f.iter().find(|x| x.subject == "P-101").unwrap();
    assert_eq!(
        (pump.page, pump.place.as_str(), pump.sure),
        (1, "x 280, y 610", Sure::Low)
    );
}

#[test]
fn hostile_pdfs_are_refused_with_a_reason() {
    let mut s = settings();
    assert!(pdf::pages(b"not a pdf", &s).unwrap_err().0.contains("%PDF"));
    // A compression bomb: 50 MB of zeros in a tiny stream.
    let bomb = {
        use std::io::Write as _;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(&vec![0u8; 50 << 20]).unwrap();
        let data = z.finish().unwrap();
        let mut pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>\nendobj\n4 0 obj\n<< /Length 9 /Filter /FlateDecode >>\nstream\n".to_vec();
        pdf.extend(data);
        pdf.extend(b"\nendstream\nendobj\n%%EOF\n");
        pdf
    };
    assert!(pdf::pages(&bomb, &s).unwrap_err().0.contains("inflates"));
    s.pages = 1;
    assert!(
        pdf::pages(&fixture("p101-datasheet.pdf"), &s)
            .unwrap_err()
            .0
            .contains("pages")
    );
    s.document_bytes = 10;
    assert!(
        read(Kind::Pid, &fixture("pid-210a.pdf"), &s)
            .unwrap_err()
            .0
            .contains("document_bytes")
    );
}

#[test]
fn a_document_is_kept_once_sealed_and_read_back_and_confirmed() {
    let s = settings();
    let mut side = Documents::new(&s);
    let bytes = fixture("pumping-a1.dexpi.xml");
    let records = side
        .keep("pumping-a1.dexpi.xml", Kind::Dexpi, &bytes, &s, 1_000)
        .unwrap();
    assert!(records.len() > 5);
    let mut chain = Chain::new(LogId::derived(EdgeId::new("edge-a").unwrap()));
    for record in &records {
        record.check_record();
        let sealed = chain.append(Record::of(record).unwrap()).unwrap();
        let back = kyubi_core::Envelope::decode(&sealed.to_bytes()).unwrap();
        assert!(owners()[0].owns(&back.record().kind()));
        assert_eq!(&back.open::<DocumentRecord>().unwrap().unwrap(), record);
        kyubi_profiler::read::Feed::feed(&mut side, &back);
    }
    // The same bytes again: nothing more to seal.
    assert!(
        side.keep("renamed.xml", Kind::Dexpi, &bytes, &s, 2_000)
            .unwrap()
            .is_empty()
    );
    let version = version(&bytes);
    assert!(
        side.evidence().is_empty(),
        "nothing is evidence before a person confirms"
    );
    side.take(DocumentRecord::DocumentDecision {
        version: version.clone(),
        confirmed: true,
        by: "engineer".into(),
        at_ms: 3_000,
        findings: 0,
    });
    let look = side.look();
    assert_eq!(look.documents.len(), 1);
    assert_eq!(
        look.documents[0].decision,
        Some((true, "engineer".into(), 3_000))
    );
    assert_eq!(side.evidence().len(), look.documents[0].findings.len());
}

trait CheckRecord {
    fn check_record(&self);
}
impl CheckRecord for DocumentRecord {
    fn check_record(&self) {
        kyubi_core::RecordKind::check(self).unwrap();
    }
}

/// A one-page PDF (uncompressed content) with the given annotation objects on its page.
fn annotated(annots: &[&str]) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
    ];
    let refs: Vec<String> = (0..annots.len())
        .map(|i| format!("{} 0 R", i + 5))
        .collect();
    objects.push(format!(
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Annots [{}] >>",
        refs.join(" ")
    ));
    let content = "BT /F1 11 Tf 56 780 Td (Pump P-101 datasheet) Tj ET";
    objects.push(format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    ));
    objects.extend(annots.iter().map(|a| (*a).to_owned()));
    let mut out = String::from("%PDF-1.4\n");
    for (i, body) in objects.iter().enumerate() {
        out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
    }
    out.push_str("%%EOF\n");
    out.into_bytes()
}

#[test]
fn a_persons_notes_on_a_pdf_are_findings_with_page_and_place_and_are_searchable() {
    // "Seal replaced 2026" as UTF-16BE with its byte order mark.
    let wide: String = "FEFF"
        .chars()
        .chain(
            "Seal replaced 2026"
                .encode_utf16()
                .flat_map(|u| format!("{u:04X}").chars().collect::<Vec<_>>()),
        )
        .collect();
    let bytes = annotated(&[
        "<< /Type /Annot /Subtype /Text /Rect [400 700 420 720] /Contents (Check P-101 alarm   limit) >>",
        &format!("<< /Type /Annot /Subtype /FreeText /Rect [100 90 300 60] /Contents <{wide}> >>"),
        "<< /Type /Annot /Subtype /Link /Rect [0 0 10 10] /Contents (not a note) >>",
        "<< /Type /Annot /Subtype /Popup /Rect [0 0 10 10] /Contents (a pop-up repeats its parent) >>",
        "<< /Type /Annot /Subtype /Widget /Contents (a form field) >>",
        "<< /Type /Annot /Subtype /TextField /Contents (not a /Text) >>",
    ]);
    let read = read(Kind::Datasheet, &bytes, &settings()).unwrap();
    let notes: Vec<&Finding> = read
        .findings
        .iter()
        .filter(|f| f.kind == "annotation")
        .collect();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(has(
        &read.findings,
        "annotation",
        "P-101",
        "Check P-101 alarm limit"
    ));
    assert!(has(
        &read.findings,
        "annotation",
        "page 1",
        "Seal replaced 2026"
    ));
    let first = notes.iter().find(|f| f.subject == "P-101").unwrap();
    assert_eq!(
        (
            first.page,
            first.place.as_str(),
            first.sure,
            first.how.as_str()
        ),
        (1, "note at x 400, y 700", Sure::Low, "annotation")
    );
    let second = notes.iter().find(|f| f.subject == "page 1").unwrap();
    assert_eq!(second.place, "note at x 100, y 60");
    // Searched with the page's text.
    let passages = index::passages(Kind::Datasheet, &bytes, &settings()).unwrap();
    assert!(
        passages
            .iter()
            .any(|(page, text)| *page == 1 && text.contains("Seal replaced 2026"))
    );
    // A P&ID's notes are read the same way; a page's character budget bounds them.
    let pid = read_pid(&bytes);
    assert!(has(&pid, "annotation", "P-101", "Check P-101 alarm limit"));
    let tight = Settings {
        page_chars: 30,
        ..settings()
    };
    let bounded = super::read(Kind::Datasheet, &bytes, &tight).unwrap();
    assert!(
        bounded
            .findings
            .iter()
            .all(|f| f.kind != "annotation" || f.value.len() <= 30)
    );
    assert!(
        bounded
            .findings
            .iter()
            .filter(|f| f.kind == "annotation")
            .count()
            < 2
    );
}

fn read_pid(bytes: &[u8]) -> Vec<Finding> {
    super::read(Kind::Pid, bytes, &settings()).unwrap().findings
}

fn kept_record(version: &str, evidence: Option<u32>) -> DocumentRecord {
    DocumentRecord::DocumentKept {
        name: "example.plcopen.xml".into(),
        kind: Kind::Plc,
        version: version.into(),
        bytes: 1,
        pages: 1,
        at_ms: 1,
        evidence,
    }
}

fn evidence_record(version: &str, n: u32) -> DocumentRecord {
    DocumentRecord::DocumentEvidence {
        version: version.into(),
        finding: Finding {
            item: None,
            other_item: None,
            status: None,
            frame: None,
            position: None,
            relation: None,
            name: None,
            kind: "tag".into(),
            subject: format!("EXAMPLE_V{n}"),
            value: "INT".into(),
            page: n,
            place: String::new(),
            sure: Sure::High,
            how: "plc:example".into(),
        },
    }
}

#[test]
fn a_version_sealed_in_batches_is_shown_only_once_all_of_its_evidence_is_in() {
    let mut documents = Documents::new(&settings());
    documents.take(kept_record("v", Some(3)));
    documents.take(evidence_record("v", 1));
    documents.take(evidence_record("v", 2));
    assert!(!documents.has("v"));
    assert_eq!(documents.sealing("v"), Some((3, 2)));
    documents.take(evidence_record("v", 3));
    assert!(documents.has("v"));
    assert_eq!(documents.sealing("v"), None);
    assert_eq!(documents.get("v").unwrap().findings.len(), 3);
    // A start read again differently (other settings) begins the version anew.
    documents.take(kept_record("w", Some(2)));
    documents.take(evidence_record("w", 1));
    documents.take(kept_record("w", Some(1)));
    assert_eq!(documents.sealing("w"), Some((1, 0)));
    documents.take(evidence_record("w", 9));
    assert_eq!(documents.get("w").unwrap().findings.len(), 1);
    // A version with no findings is shown at once.
    documents.take(kept_record("x", Some(0)));
    assert!(documents.has("x"));
}

#[test]
fn a_kept_record_of_the_first_kind_version_is_read_and_shown_at_once() {
    use kyubi_core::RecordKind as _;
    // Version 1 had no evidence count: the version is shown at once, its evidence as it comes.
    let mut enc = Encoder::new(b"");
    enc.text("example.plcopen.xml")
        .text("plc")
        .text("v1")
        .u64(1)
        .u32(1)
        .i64(1);
    let bytes = enc.into_bytes();
    let mut dec = Decoder::new(&bytes);
    dec.bytes().unwrap();
    let read = DocumentRecord::decode_body("DocumentKept", 1, &mut dec).unwrap();
    assert_eq!(read, kept_record("v1", None));
    let mut documents = Documents::new(&settings());
    documents.take(read);
    assert!(documents.has("v1"));
    documents.take(evidence_record("v1", 1));
    assert_eq!(documents.get("v1").unwrap().findings.len(), 1);
    // Version 2 says how many follow, and reads back the same.
    let v2 = crate::version(b"EXAMPLE document");
    let sealed = Record::of(&kept_record(&v2, Some(7))).unwrap();
    assert_eq!(
        sealed.open::<DocumentRecord>().unwrap().unwrap(),
        kept_record(&v2, Some(7))
    );
}

#[test]
fn evidence_source_fields_round_trip_and_older_records_read_without_them() {
    use kyubi_core::RecordKind as _;
    let mut enc = Encoder::new(b"");
    enc.text("version")
        .text("connection")
        .text("A")
        .text("B")
        .u32(0)
        .text("pipe 1")
        .u8(Sure::High.code())
        .text("dexpi");
    let bytes = enc.into_bytes();
    let mut dec = Decoder::new(&bytes);
    dec.bytes().unwrap();
    let mut evidence = DocumentRecord::decode_body("DocumentEvidence", 2, &mut dec).unwrap();
    let DocumentRecord::DocumentEvidence { finding, .. } = &mut evidence else {
        panic!("expected evidence")
    };
    assert_eq!(
        (&finding.item, &finding.other_item, &finding.status),
        (&None, &None, &None)
    );
    assert_eq!(finding.frame, None);
    assert_eq!(finding.position, None);
    let mut json = serde_json::to_value(&*finding).unwrap();
    for key in ["frame", "position", "item", "other_item", "status"] {
        json.as_object_mut().unwrap().remove(key);
    }
    assert_eq!(serde_json::from_value::<Finding>(json).unwrap(), *finding);
    finding.frame = Some(Box::new(DrawingFrame {
        unit: Some("mm".into()),
        y_grows: "up".into(),
        bounds: [-100, 0, 500, 200],
    }));
    finding.position = Some(Box::new(DrawingPosition {
        point: [-50, 100],
        extent: Some([-60, 90, -40, 110]),
    }));
    finding.item = Some("A1".into());
    finding.other_item = Some("B2".into());
    finding.status = Some("inferred from the drawing".into());
    let mut enc = Encoder::new(b"");
    evidence.encode_body(&mut enc);
    let bytes = enc.into_bytes();
    let mut dec = Decoder::new(&bytes);
    dec.bytes().unwrap();
    assert_eq!(
        DocumentRecord::decode_body("DocumentEvidence", DocumentRecord::VERSION, &mut dec).unwrap(),
        evidence
    );
}
