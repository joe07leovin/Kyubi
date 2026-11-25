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
    let answer = kyubi_sandbox::run(
        Path::new(env!("CARGO_BIN_EXE_kyubi")),
        kyubi_documents::plc::CONFINED_TASK,
        &kyubi_documents::plc::confined_input(settings, bytes),
        kyubi_sandbox::Limits::shipped().unwrap(),
    )
    .map_err(|e| e.to_string())?;
    kyubi_documents::plc::confined_findings(&answer).map_err(|e| e.0)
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
