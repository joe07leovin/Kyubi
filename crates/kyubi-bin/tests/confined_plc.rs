//! A PLC program export is read by a confined child of the program (kyubi-sandbox): a public
//! export (testdata/documents/plc/SOURCES.md) gives its findings, a hostile one is refused with
//! the reader's reason, and the child is handed the site's bounds.
#![cfg(feature = "screen")]
#![allow(clippy::unwrap_used)]
use std::path::Path;

fn confined(
    bytes: &[u8],
    settings: &kyubi_documents::Settings,
) -> Result<Vec<kyubi_documents::Finding>, String> {
    confined_with(
        kyubi_documents::plc::CONFINED_TASK,
        &kyubi_documents::plc::confined_input(settings, bytes),
        kyubi_documents::plc::confined_findings,
    )
}
fn confined_with(
    task: &str,
    input: &[u8],
    decode: fn(&[u8]) -> Result<Vec<kyubi_documents::Finding>, kyubi_documents::Refused>,
) -> Result<Vec<kyubi_documents::Finding>, String> {
    let answer = kyubi_sandbox::run(
        Path::new(env!("CARGO_BIN_EXE_kyubi")),
        task,
        input,
        kyubi_sandbox::Limits::shipped().unwrap(),
    )
    .map_err(|e| e.to_string())?;
    decode(&answer).map_err(|e| e.0)
}

#[test]
fn a_program_is_read_in_the_confined_child_and_a_hostile_one_is_refused() {
    let settings = kyubi_documents::Settings::shipped().unwrap();
    let fixture = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/documents/plc/beremiz-first-steps.plc.xml"),
    )
    .unwrap();
    let found = confined(&fixture, &settings).unwrap();
    assert_eq!(
        found,
        kyubi_documents::plc::read("", &fixture, &settings).unwrap(),
        "the same findings as read in place"
    );
    assert!(
        found
            .iter()
            .any(|f| f.kind == "machine" && f.subject == "CounterST0")
    );
    let refused = confined(b"<project><pou>", &settings).unwrap_err();
    assert!(
        refused.contains("not a readable plcopen-tc6 export"),
        "{refused}"
    );
    // The site's bounds reach the child.
    let mut few = settings.clone();
    few.findings = 3;
    let refused = confined(&fixture, &few).unwrap_err();
    assert!(refused.contains("findings"), "{refused}");
}

#[test]
fn a_multi_megabyte_export_is_read_in_the_confined_child_within_its_limits() {
    // The size of a real plant's export (several MB, thousands of symbols); EXAMPLE names.
    let settings = kyubi_documents::Settings::shipped().unwrap();
    let mut xml = String::from(
        "<?xml version='1.0' encoding='utf-8'?>\n\
         <project xmlns:xhtml=\"http://www.w3.org/1999/xhtml\" xmlns=\"http://www.plcopen.org/xml/tc6_0201\">\n\
         <fileHeader companyName=\"EXAMPLE\" productName=\"EXAMPLE\" productVersion=\"1\" creationDateTime=\"2026-01-01T00:00:00\"/>\n\
         <contentHeader name=\"EXAMPLE generated\"><coordinateInfo><fbd><scaling x=\"0\" y=\"0\"/></fbd>\
         <ld><scaling x=\"0\" y=\"0\"/></ld><sfc><scaling x=\"0\" y=\"0\"/></sfc></coordinateInfo></contentHeader>\n\
         <types><dataTypes/><pous><pou name=\"EXAMPLE_MAIN\" pouType=\"program\"><interface><localVars>\n",
    );
    let comment = "EXAMPLE comment words for a generated symbol. ".repeat(12);
    for n in 0..5_000 {
        xml.push_str(&format!(
            "<variable name=\"EXAMPLE_V{n}\"><type><INT/></type><documentation><xhtml:p>{comment}{n}</xhtml:p></documentation></variable>\n"
        ));
    }
    xml.push_str(
        "</localVars></interface><body><ST><xhtml:p>EXAMPLE_V0 := EXAMPLE_V1;</xhtml:p></ST></body></pou></pous></types>\n\
         <instances><configurations/></instances></project>\n",
    );
    assert!(xml.len() > 2_000_000);
    let found = confined(xml.as_bytes(), &settings).unwrap();
    assert_eq!(found.len(), 5_000);
    assert_eq!(
        found,
        kyubi_documents::plc::read("", xml.as_bytes(), &settings).unwrap()
    );
}

#[test]
fn engineering_exports_run_in_the_same_confined_child_with_typed_source_identity() {
    use kyubi_documents::engineering;
    let mut settings = kyubi_documents::Settings::shipped().unwrap();
    settings.engineering = Some(
        toml::from_str(include_str!(
            "../../../testdata/documents/electrical/site-profiles.toml"
        ))
        .unwrap(),
    );
    let xml = include_bytes!("../../../testdata/documents/electrical/example-loop.aml");
    let found = confined_with(
        engineering::CONFINED_TASK,
        &engineering::confined_input(&settings, xml),
        engineering::confined_findings,
    )
    .unwrap();
    assert_eq!(found, engineering::read(xml, &settings).unwrap());
    let edge = found
        .iter()
        .find(|f| f.relationship.as_deref() == Some("drives"))
        .unwrap();
    assert_eq!(edge.item.as_deref(), Some("drive-1"));
    assert_eq!(edge.other_item.as_deref(), Some("motor-1"));
    let malformed = String::from_utf8(xml.to_vec())
        .unwrap()
        .replace("motor-1:in", "missing:in");
    assert!(
        confined_with(
            engineering::CONFINED_TASK,
            &engineering::confined_input(&settings, malformed.as_bytes()),
            engineering::confined_findings
        )
        .is_err()
    );
    settings.findings = 4;
    assert!(
        confined_with(
            engineering::CONFINED_TASK,
            &engineering::confined_input(&settings, xml),
            engineering::confined_findings
        )
        .unwrap_err()
        .contains("findings")
    );
}
