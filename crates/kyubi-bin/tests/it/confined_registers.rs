//! An Excel register list is read by a confined child of the program (kyubi-sandbox): its rows
//! become register findings with sheet and row, a broken workbook is refused with its reason.
#![cfg(feature = "screen")]
#![allow(clippy::unwrap_used)]
use std::path::Path;

fn confined(bytes: &[u8]) -> Result<Vec<kyubi_documents::Finding>, String> {
    let settings = kyubi_documents::Settings::shipped().unwrap();
    let answer = kyubi_sandbox::run(
        Path::new(env!("CARGO_BIN_EXE_kyubi")),
        kyubi_documents::workbook::CONFINED_TASK,
        &kyubi_documents::workbook::confined_input(&settings, bytes),
        kyubi_sandbox::Limits::shipped().unwrap(),
    )
    .map_err(|e| e.to_string())?;
    kyubi_documents::workbook::confined_findings(&answer).map_err(|e| e.0)
}

#[test]
fn an_excel_register_list_is_read_in_the_confined_child() {
    let mut book = rust_xlsxwriter::Workbook::new();
    let sheet = book.add_worksheet().set_name("EXAMPLE").unwrap();
    for (c, h) in ["Register", "Description", "Data type", "Unit"]
        .iter()
        .enumerate()
    {
        sheet
            .write_string(0, u16::try_from(c).unwrap(), *h)
            .unwrap();
    }
    sheet.write_number(1, 0, 30001).unwrap();
    sheet.write_string(1, 1, "Voltage L1-N").unwrap();
    sheet.write_string(1, 2, "FLOAT32").unwrap();
    sheet.write_string(1, 3, "V").unwrap();
    let found = confined(&book.save_to_buffer().unwrap()).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].value, "input/0/float32 unit V");
    assert_eq!(found[0].place, "sheet EXAMPLE, row 2");
    let refused = confined(b"PK\x03\x04 not a workbook").unwrap_err();
    assert!(refused.contains("not a readable workbook"), "{refused}");
}
