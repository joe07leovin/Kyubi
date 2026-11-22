//! The workbook round-trips to the same rows as the CSV, and has the layout ADR 0009 ("Workbook for
//! OT engineers") asks for: Tags, Site rules, Allowed words and a hidden Technical sheet.

#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read as _};

use calamine::{Data, Reader as _, Xlsx, open_workbook_from_rs};
use kyubi_context::mapping_ontology::Unit;
use kyubi_context::mapping_prefill::{RuleMeans, SiteRule};
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context::mapping_schema::{
    AllowedSource, Column, Group, MappingSchema, Required, SchemaVersion, Sheet,
};
use kyubi_mapping_xlsx::{
    APPROVED_VIA, AllowedTerm, AllowedValues, DECLINED_VIA, EquipmentAnswers, MappingXlsxError,
    RuleLine, WorkbookData, read_workbook, read_xlsx, read_xlsx_with, write_workbook, write_xlsx,
    write_xlsx_with,
};
use rust_xlsxwriter::Workbook;

fn term(name: &str, description: &str, parent: &str) -> AllowedTerm {
    AllowedTerm {
        name: name.into(),
        description: description.into(),
        parent: parent.into(),
    }
}

fn unit(code: &str, display: &str) -> Unit {
    Unit {
        code: code.into(),
        display: display.into(),
        measures: None,
    }
}

fn allowed() -> AllowedValues {
    AllowedValues {
        equipment_classes: vec![
            term("tank", "holds liquid", ""),
            term("pump", "moves liquid", ""),
            term("reactor", "reacts", "vessel"),
        ],
        signal_properties: vec![term("level", "how full", ""), term("flow", "per time", "")],
        units: vec![unit("degC", "°C"), unit("m3/h", "m³/h")],
    }
}

#[allow(clippy::too_many_arguments)]
fn row(
    number: usize,
    address: &str,
    source_name: &str,
    unit: &str,
    equipment: &str,
    signal: &str,
    status: &str,
    min: &str,
    max: &str,
) -> RawMappingRow {
    RawMappingRow {
        slot_aliases: Default::default(),
        row: number,
        device: "opc-plc".into(),
        address: address.into(),
        equipment: equipment.into(),
        signal: signal.into(),
        uom: "m3/h".into(),
        uom_ucum: "m3/h".into(),
        min: min.into(),
        max: max.into(),
        status: status.into(),
        display_name: format!("Orig {signal}"),
        tag_name: source_name.to_owned(),
        equipment_class: if equipment.starts_with("pump") {
            "pump".into()
        } else {
            "tank".into()
        },
        signal_property: "level".into(),
        reason: String::new(),
        guessed: String::new(),
        not_found: String::new(),
        confidence: String::new(),
        confidence_reason: String::new(),
        cells: Default::default(),
        extra: Vec::new(),
    }
    .with_cells([
        ("site", "pbg".into()),
        ("area", "salts".into()),
        ("unit", unit.into()),
        ("batch_role", String::new()),
    ])
}

/// Five tags; their rows are 5 to 9 on the Tags sheet (progress, group bar, headers and example
/// come first).
fn sample() -> Vec<RawMappingRow> {
    vec![
        row(
            5,
            "nsu=x;s=A",
            "A",
            "u200",
            "tk-201",
            "level",
            "confirmed",
            "0",
            "100.5",
        ),
        row(
            6,
            "nsu=x;s=B",
            "B",
            "u200",
            "tk-201",
            "temp",
            "suggested",
            "-10",
            "50",
        ),
        row(
            7,
            "nsu=x;s=C",
            "C",
            "u200",
            "pump-1",
            "flow",
            "suggested",
            "",
            "",
        ),
        row(
            8,
            "nsu=x;s=D",
            "D",
            "u300",
            "pump-1",
            "flow",
            "ignore",
            "1e3",
            "abc",
        ),
        RawMappingRow {
            row: 9,
            device: "opc-plc".into(),
            address: "nsu=x;s=E".into(),
            tag_name: "E".into(),
            status: "suggested".into(),
            ..RawMappingRow::default()
        },
    ]
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    zip.by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

/// The workbook with some cells changed, as an engineer's edit would: every sheet is read and
/// written again, then the edits are applied. `(sheet, zero-based row, zero-based column, text)`.
fn edited(bytes: &[u8], edits: &[(&str, u32, u16, &str)]) -> Vec<u8> {
    let mut book: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes)).unwrap();
    let mut out = Workbook::new();
    for name in book.sheet_names() {
        let range = book.worksheet_range(&name).unwrap();
        let sheet = out.add_worksheet();
        sheet.set_name(&name).unwrap();
        let (row0, col0) = range.start().unwrap_or((0, 0));
        for (r, cells) in range.rows().enumerate() {
            for (c, cell) in cells.iter().enumerate() {
                let r = row0 + u32::try_from(r).unwrap();
                let c = u16::try_from(col0 + u32::try_from(c).unwrap()).unwrap();
                match cell {
                    Data::String(s) => {
                        sheet.write_string(r, c, s).unwrap();
                    }
                    Data::Float(f) => {
                        sheet.write_number(r, c, *f).unwrap();
                    }
                    _ => {}
                }
            }
        }
        for (sheet_name, r, c, value) in edits {
            if *sheet_name == name {
                if value.is_empty() {
                    // Clearing a cell: an empty string is read as nothing.
                    sheet.write_string(*r, *c, " ").unwrap();
                } else {
                    sheet.write_string(*r, *c, *value).unwrap();
                }
            }
        }
    }
    out.save_to_buffer().unwrap()
}

fn sheet_rows(bytes: &[u8], name: &str) -> Vec<Vec<String>> {
    let mut book: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes)).unwrap();
    book.worksheet_range(name)
        .unwrap()
        .rows()
        .map(|cells| {
            cells
                .iter()
                .map(|c| match c {
                    Data::String(s) => s.clone(),
                    Data::Float(f) => f.to_string(),
                    _ => String::new(),
                })
                .collect()
        })
        .collect()
}

#[test]
fn rows_round_trip_with_their_sheet_row_numbers() {
    let rows = sample();
    let back = read_xlsx(
        &schema_fixture::schema(),
        &write_xlsx(&schema_fixture::schema(), &rows, &allowed()).unwrap(),
    )
    .unwrap();
    // A number cell reads back as a person would type it.
    let mut expected = rows;
    "1000".clone_into(&mut expected[3].min);
    assert_eq!(back, expected);
}

#[test]
fn there_are_six_sheets_in_order_and_the_technical_one_is_hidden() {
    let bytes = write_xlsx(&schema_fixture::schema(), &[], &allowed()).unwrap();
    let book = part(&bytes, "xl/workbook.xml");
    let order: Vec<usize> = [
        "How to",
        "Tags",
        "Equipment summary",
        "Site rules (advanced)",
        "Allowed words",
        "Technical",
    ]
    .iter()
    .map(|n| book.find(&format!("name=\"{n}\"")).unwrap())
    .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{book}");
    assert!(!book.contains("name=\"Equipment\"") && !book.contains("name=\"Signals\""));
    let sheets: Vec<&str> = book.split("<sheet ").skip(1).collect();
    assert_eq!(sheets.len(), 6);
    assert_eq!(
        sheets
            .iter()
            .filter(|s| s.contains("state=\"hidden\""))
            .count(),
        1
    );
    assert!(sheets[5].contains("state=\"hidden\""), "{book}");
    assert!(
        read_xlsx(&schema_fixture::schema(), &bytes)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_tags_sheet_puts_the_decision_first_and_has_no_group_colours() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let rows = sheet_rows(&bytes, "Tags");
    assert_eq!(
        rows[2],
        [
            "PLC tag",
            "Use it?",
            "Confidence",
            "Equipment",
            "Machine type",
            "Signal",
            "Measures",
            "Area",
            "Process unit",
            "Instrument tag",
            "Eng. units",
            "Range low",
            "Range high",
            "Batch tag?",
            "Signal sort",
            "Note"
        ]
    );
    // The top line: site, device, schema version (no export time was given).
    assert!(rows[1][0].starts_with("Site: pbg"), "{:?}", rows[1]);
    assert!(rows[1][0].contains("Device: opc-plc"), "{:?}", rows[1]);
    assert!(rows[1][0].contains("Schema version 1."), "{:?}", rows[1]);
    // The grey example row, then one row per tag; the PLC tag is the tag's own name.
    assert!(rows[3][0].starts_with("Example: "), "{:?}", rows[3]);
    assert_eq!(rows[4][0], "A");
    assert_eq!(rows[8][0], "E");
    assert_eq!(rows.len(), 9);
    // Progress: reviewed (Yes + No), Yes, No; what needs fixing beside it (the one Yes row is whole).
    assert_eq!(
        rows[0][0], "Reviewed 2 of 5 \u{b7} Yes 1 \u{b7} No 1",
        "{:?}",
        rows[0]
    );
    assert_eq!(rows[0][2], "First check, needs fixing: 0", "{:?}", rows[0]);
    // No coloured group bars: nothing merged, none of the old group colours.
    let styles = part(&bytes, "xl/styles.xml");
    for colour in ["FF2F75B5", "FF548235", "FF7030A0", "FFC55A11"] {
        assert!(!styles.contains(colour), "{colour}");
    }
    let tags = part(&bytes, "xl/worksheets/sheet2.xml");
    assert!(!tags.contains("<mergeCell"), "{tags}");
    // The PLC tag and Use it? stay in view.
    assert!(tags.contains("state=\"frozen\""));
    assert!(tags.contains("xSplit=\"2\""), "{tags}");
    assert!(tags.contains("<autoFilter ref=\"A3:P9\""));
}

#[test]
fn the_needs_fixing_count_is_red_when_it_is_not_zero() {
    // The last tag is a Yes with every cell empty.
    let mut rows = sample();
    "confirmed".clone_into(&mut rows[4].status);
    let bytes = write_xlsx(&schema_fixture::schema(), &rows, &allowed()).unwrap();
    assert_eq!(
        sheet_rows(&bytes, "Tags")[0][2],
        "First check, needs fixing: 1"
    );
    let tags = part(&bytes, "xl/worksheets/sheet2.xml");
    assert!(tags.contains("SUMPRODUCT(($B$5:$B$9=\"Yes\")"), "{tags}");
    assert!(tags.contains("sqref=\"C1\""), "{tags}");
    assert!(part(&bytes, "xl/styles.xml").contains("FFC00000"));
}

#[test]
fn every_header_has_hover_help_and_the_row_under_it_is_an_example() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let comments = part(&bytes, "xl/comments1.xml");
    // The help of Measures comes from the schema's description of the column.
    assert!(comments.contains("Pick from the list"), "{comments}");
    let rows = sheet_rows(&bytes, "Tags");
    assert_eq!(comments.matches("<comment ").count(), rows[2].len());
    assert_eq!(rows[3][1], "Yes");
    assert_eq!(rows[3][7], "Salts Area");
    // The help for Signal and Measures names them together, with an example.
    assert!(
        comments.contains("Signal: Discharge pressure (this machine's own name for it) \u{b7} Measures: pressure (a word"),
        "{comments}"
    );
    assert!(
        part(&bytes, "xl/styles.xml").contains("<i/>"),
        "grey italic example"
    );
}

#[test]
fn no_symbols_or_emojis_only_plain_text() {
    // The workbook's own words; a units table may write a unit with a symbol (°C), as people do.
    let words = AllowedValues {
        units: Vec::new(),
        ..allowed()
    };
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &words).unwrap();
    for name in ["xl/sharedStrings.xml", "xl/comments1.xml"] {
        // The middle dot only separates parts of a line.
        let text = part(&bytes, name).replace('\u{b7}', "-");
        assert!(
            text.is_ascii(),
            "{name}: {}",
            text.chars().find(|c| !c.is_ascii()).unwrap()
        );
    }
}

#[test]
fn drop_downs_read_exactly_the_allowed_words() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let formulas = |xml: &str| -> Vec<String> {
        xml.split("<formula1>")
            .skip(1)
            .filter_map(|s| s.split("</formula1>").next())
            .map(str::to_owned)
            .collect()
    };
    // Use it?, Machine type, Measures, Batch tag
    assert_eq!(
        formulas(&part(&bytes, "xl/worksheets/sheet2.xml")),
        [
            "'Allowed words'!$H$2:$H$4",
            "'Allowed words'!$K$2:$K$4",
            "'Allowed words'!$A$2:$A$3",
            "'Allowed words'!$E$2:$E$8"
        ]
    );
    let words = sheet_rows(&bytes, "Allowed words");
    let column = |at: usize, count: usize| -> Vec<String> {
        words
            .iter()
            .take(count)
            .map(|r| r.get(at).cloned().unwrap_or_default())
            .collect()
    };
    assert_eq!(column(0, 3), ["Measures", "level", "flow"]);
    assert_eq!(column(1, 2)[1], "how full");
    assert_eq!(column(4, 3), ["Batch tag", "None", "Batch ID"]);
    assert_eq!(column(7, 4), ["Use it?", "Yes", "No", "Not sure"]);
    assert_eq!(
        column(10, 4),
        ["Equipment class", "tank", "pump", "reactor"]
    );
    assert_eq!(column(11, 2)[1], "holds liquid");
    // Every word has a meaning on its row.
    assert!(words.iter().skip(1).take(2).all(|r| !r[1].is_empty()));
}

#[test]
fn only_use_it_has_strong_colours_and_a_needed_cell_is_red() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let tags = part(&bytes, "xl/worksheets/sheet2.xml");
    for answer in ["Yes", "No", "Not sure"] {
        assert!(
            tags.contains(&format!("$B5=&quot;{answer}&quot;"))
                || tags.contains(&format!("$B5=\"{answer}\"")),
            "{answer}"
        );
    }
    // The answer colours cover the Use it? column and nothing else.
    for block in tags.split("<conditionalFormatting ").skip(1) {
        if block.contains("$B5=&quot;Yes&quot;)") || block.contains("<formula>$B5=") {
            assert!(block.starts_with("sqref=\"B5:B9\""), "{block}");
        }
    }
    // A required cell (Equipment, Signal, Area, Process unit) goes red for Yes when empty.
    for letter in ["D", "F", "H", "I"] {
        assert!(
            tags.contains(&format!("AND($B5=&quot;Yes&quot;,LEN(TRIM({letter}5))=0)"))
                || tags.contains(&format!("AND($B5=\"Yes\",LEN(TRIM({letter}5))=0)")),
            "{letter}"
        );
    }
    assert!(
        !tags.contains("LEN(TRIM(G5))") && !tags.contains("LEN(TRIM(C5))"),
        "Measures and Confidence are never required"
    );
    assert!(tags.contains("stopIfTrue=\"1\""));
    let styles = part(&bytes, "xl/styles.xml");
    for colour in ["FFFFF2CC", "FFC6EFCE", "FFD9D9D9", "FFFF9C9C"] {
        assert!(styles.contains(colour), "{colour}");
    }
}

#[test]
fn the_plc_tag_is_locked_and_the_rest_of_a_row_is_not() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let tags = part(&bytes, "xl/worksheets/sheet2.xml");
    assert!(tags.contains("<sheetProtection"), "{tags}");
    assert!(part(&bytes, "xl/styles.xml").contains("<protection locked=\"0\"/>"));
}

#[test]
fn use_it_reads_as_yes_no_not_sure_and_a_cleared_cell_stays_cleared() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let back = read_xlsx(
        &schema_fixture::schema(),
        &edited(
            &bytes,
            &[
                ("Tags", 5, 1, "Yes"),
                ("Tags", 6, 1, "no"),
                ("Tags", 7, 1, "Not sure"),
                // Cleared by hand: visible cells are authoritative; the hidden sheet never refills them.
                ("Tags", 4, 1, ""),
                ("Tags", 4, 12, ""),
            ],
        ),
    )
    .unwrap();
    assert_eq!(back[0].status, "", "a cleared Yes is imported as cleared");
    assert_eq!(
        back[0].max, "",
        "a cleared range limit is imported as cleared"
    );
    assert_eq!(back[1].status, "confirmed");
    assert_eq!(back[2].status, "ignore");
    assert_eq!(back[3].status, "suggested");
}

#[test]
fn a_tag_the_export_did_not_write_is_refused_and_every_one_is_reported() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let error = read_xlsx(
        &schema_fixture::schema(),
        &edited(
            &bytes,
            &[("Tags", 5, 0, "Typed by hand"), ("Tags", 7, 0, "")],
        ),
    )
    .unwrap_err();
    let MappingXlsxError::UnknownTags(tags) = &error else {
        panic!("{error}");
    };
    assert_eq!(tags.0.len(), 2);
    let message = error.to_string();
    assert!(
        message.contains("row 6: the PLC tag \"Typed by hand\" is not one the export wrote"),
        "{message}"
    );
    assert!(message.contains("row 8: the PLC tag is empty"), "{message}");
}

#[test]
fn a_tag_no_longer_found_is_kept_and_marked() {
    let mut rows = sample();
    "yes".clone_into(&mut rows[1].not_found);
    "BadSecurityModeInsufficient".clone_into(&mut rows[2].reason);
    let bytes = write_xlsx(&schema_fixture::schema(), &rows, &allowed()).unwrap();
    let sheet = sheet_rows(&bytes, "Tags");
    let note = sheet[2].iter().position(|header| header == "Note").unwrap();
    assert!(
        sheet[5][note].starts_with("No longer found in the PLC"),
        "{:?}",
        sheet[5]
    );
    assert_eq!(sheet[6][note], "BadSecurityModeInsufficient");
    assert_eq!(sheet[4].get(note).map_or("", String::as_str), "");
    let back = read_xlsx(&schema_fixture::schema(), &bytes).unwrap();
    assert_eq!(back[1].not_found, "yes");
    assert_eq!(back[2].reason, "BadSecurityModeInsufficient");
}

#[test]
fn guessed_cells_are_lighter_until_an_engineer_changes_them() {
    let mut rows = sample();
    rows[0].guessed = "area=salts;unit=u200".into();
    let bytes = write_xlsx(&schema_fixture::schema(), &rows, &allowed()).unwrap();
    // One subtle style, applied by a rule that compares the cell with the suggestion kept on the
    // Technical sheet: a cell that no longer equals it stops being light.
    let tags = part(&bytes, "xl/worksheets/sheet2.xml");
    assert!(tags.contains("FIND(\";area=\"&amp;H5&amp;\";\""), "{tags}");
    assert!(part(&bytes, "xl/styles.xml").contains("FF8C8C8C"));
    let technical = sheet_rows(&bytes, "Technical");
    let at = technical[0]
        .iter()
        .position(|h| h == "suggested as shown")
        .unwrap();
    assert_eq!(technical[1][at], "area=salts;unit=u200");
    assert_eq!(technical[2].get(at).map_or("", String::as_str), "");
    // The engineer types over the unit: it is no longer a guess.
    let back = read_xlsx(
        &schema_fixture::schema(),
        &edited(&bytes, &[("Tags", 4, 8, "u999")]),
    )
    .unwrap();
    assert!(back[0].is_guess("area"));
    assert!(!back[0].is_guess("unit"));
    assert_eq!(back[0].cell("unit"), "u999");
}

#[test]
fn the_technical_sheet_is_keyed_by_plc_tag_with_what_tags_does_not_show() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let rows = sheet_rows(&bytes, "Technical");
    let head = &rows[0];
    for name in ["PLC tag", "address", "uom_ucum", "display_name", "reason"] {
        assert!(head.iter().any(|h| h == name), "{name} in {head:?}");
    }
    for name in ["status", "min", "max"] {
        assert!(
            !head.iter().any(|h| h == name),
            "{name} is a visible cell, not a hidden one"
        );
    }
    let at = |name: &str| head.iter().position(|h| h == name).unwrap();
    assert_eq!(rows[1][0], "A");
    assert_eq!(rows[1][at("address")], "nsu=x;s=A");
    assert_eq!(rows[1][at("uom_ucum")], "m3/h");
    assert_eq!(rows[1][at("display_name")], "Orig level");
}

#[test]
fn the_tags_sheet_follows_the_standards_that_are_on() {
    let isa88 =
        schema_fixture::schema().for_packs(&std::collections::BTreeSet::from(["isa88".to_owned()]));
    let rows = sample();
    let bytes = write_xlsx_with(&isa88, &rows, &allowed()).unwrap();
    let head = &sheet_rows(&bytes, "Tags")[2];
    assert_eq!(
        head,
        &[
            "PLC tag",
            "Use it?",
            "Confidence",
            "Equipment",
            "Machine type",
            "Signal",
            "Measures",
            "Process unit",
            "Eng. units",
            "Range low",
            "Range high",
            "Batch tag?",
            "Signal sort",
            "Note"
        ]
    );
    let back = read_xlsx_with(&isa88, &bytes).unwrap();
    for (a, b) in rows.iter().zip(&back) {
        assert_eq!(
            (&a.address, &a.cell("unit"), &a.equipment),
            (&b.address, &b.cell("unit"), &b.equipment)
        );
        // A cell the sheet does not show is blank on the way back; the CSV keeps every column.
        assert_eq!(b.cell("area"), "");
    }
}

#[test]
fn site_rules_round_trip_and_a_proposal_waits_for_a_yes() {
    let rules = vec![
        RuleLine {
            rule: SiteRule {
                contains: "SALZ".into(),
                means: RuleMeans::new("area", "area", "salts".into()),
            },
            status: MappingStatus::Confirmed,
            note: String::new(),
        },
        RuleLine {
            rule: SiteRule {
                contains: "v".into(),
                means: RuleMeans::new("equipment_class", "equipment class", "vessel".into()),
            },
            status: MappingStatus::Suggested,
            note: "Proposed: 5 corrected rows follow this pattern. Say Yes to use it.".into(),
        },
    ];
    let data = WorkbookData {
        rows: sample(),
        rules: rules.clone(),
        ..WorkbookData::default()
    };
    let schema = schema_fixture::schema();
    let bytes = write_workbook(&schema, &data, &allowed()).unwrap();
    let back = read_workbook(&schema, &bytes).unwrap();
    assert_eq!(back.rules, rules);
    let sheet = sheet_rows(&bytes, "Site rules (advanced)");
    assert_eq!(
        sheet[0][..4],
        ["A tag that contains", "Means", "This value", "Use it?"]
    );
    // One worked example under the headers, then the rules.
    assert!(sheet[1][0].starts_with("Example: "), "{:?}", sheet[1]);
    assert_eq!(sheet[2][..4], ["SALZ", "area", "salts", "Yes"]);
    assert_eq!(sheet[3][3], "Not sure");
    // The kinds and answers are drop-downs.
    let xml = part(&bytes, "xl/worksheets/sheet4.xml");
    assert!(
        xml.contains("equipment class,measures,eng. units,area,process unit"),
        "{xml}"
    );
    // A rule that says nothing sensible is refused with its row.
    let bad = read_workbook(
        &schema,
        &edited(
            &bytes,
            &[
                ("Site rules (advanced)", 4, 0, "tk"),
                ("Site rules (advanced)", 4, 1, "means"),
                ("Site rules (advanced)", 4, 2, "x"),
            ],
        ),
    )
    .unwrap_err();
    assert!(
        bad.to_string()
            .contains("Site rules, row 5: \"means\" is not something a rule can say"),
        "{bad}"
    );
    // A rule typed without an answer, or with one that is not Yes, No or Not sure, is an error:
    // only an explicit Yes applies.
    let typed = [
        ("Site rules (advanced)", 4, 0, "tk"),
        ("Site rules (advanced)", 4, 1, "Equipment Class"),
        ("Site rules (advanced)", 4, 2, "tank"),
    ];
    let blank = read_workbook(&schema, &edited(&bytes, &typed)).unwrap_err();
    assert!(
        blank
            .to_string()
            .contains("Site rules, row 5: \"Use it?\" is empty"),
        "{blank}"
    );
    let mut maybe = typed.to_vec();
    maybe.push(("Site rules (advanced)", 4, 3, "perhaps"));
    let invalid = read_workbook(&schema, &edited(&bytes, &maybe)).unwrap_err();
    assert!(
        invalid.to_string().contains("\"perhaps\" is not an answer"),
        "{invalid}"
    );
    maybe.pop();
    maybe.push(("Site rules (advanced)", 4, 3, "Yes"));
    let good = read_workbook(&schema, &edited(&bytes, &maybe)).unwrap();
    assert_eq!(good.rules[2].status, MappingStatus::Confirmed);
    assert_eq!(
        good.rules[2].rule.means,
        RuleMeans::new("equipment_class", "equipment class", "tank".into())
    );
}

#[test]
fn the_allowed_words_sheet_lists_the_class_guessed_for_each_piece_of_equipment() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let words = sheet_rows(&bytes, "Allowed words");
    let at = words[0].iter().position(|h| h == "Your equipment").unwrap();
    let equipment: Vec<(&str, &str)> = words
        .iter()
        .skip(1)
        .map(|r| {
            (
                r.get(at).map_or("", String::as_str),
                r.get(at + 1).map_or("", String::as_str),
            )
        })
        .filter(|(n, _)| !n.is_empty())
        .collect();
    assert_eq!(equipment, [("tk-201", "tank"), ("pump-1", "pump")]);
}

#[test]
fn extra_columns_after_note_survive_a_round_trip() {
    let mut rows = sample();
    for (i, r) in rows.iter_mut().enumerate() {
        r.extra = vec![
            ("Plant note".to_owned(), format!("note {i}")),
            ("owner".to_owned(), "anna".to_owned()),
        ];
    }
    let bytes = write_xlsx(&schema_fixture::schema(), &rows, &allowed()).unwrap();
    let head = &sheet_rows(&bytes, "Tags")[2];
    let note = head.iter().position(|header| header == "Note").unwrap();
    assert_eq!(&head[note..], ["Note", "Plant note", "owner"]);
    let back = read_xlsx(&schema_fixture::schema(), &bytes).unwrap();
    assert_eq!(back[0].extra, rows[0].extra);
    assert_eq!(back[3].cell("Plant note"), "note 3");
    // Writing what was read changes nothing.
    let again = read_xlsx(
        &schema_fixture::schema(),
        &write_xlsx(&schema_fixture::schema(), &back, &allowed()).unwrap(),
    )
    .unwrap();
    assert_eq!(again, back);
}

#[test]
fn the_schema_version_is_written_and_an_unknown_major_is_refused() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    assert!(part(&bytes, "xl/sharedStrings.xml").contains("Schema version 1.1"));

    let schema = |major, minor| {
        MappingSchema::new(
            SchemaVersion { major, minor },
            schema_fixture::schema().columns().to_vec(),
        )
    };
    let newer = write_xlsx_with(&schema(2, 0), &sample(), &allowed()).unwrap();
    let error = read_xlsx(&schema_fixture::schema(), &newer).unwrap_err();
    assert!(matches!(error, MappingXlsxError::Schema(_)));
    let message = error.to_string();
    assert!(
        message.contains("version 2.0") && message.contains("reads version 1.x"),
        "{message}"
    );
    // A newer minor version only adds columns: read.
    let minor = write_xlsx_with(&schema(1, 4), &sample(), &allowed()).unwrap();
    assert_eq!(
        read_xlsx(&schema_fixture::schema(), &minor).unwrap().len(),
        5
    );
}

#[test]
fn a_column_added_to_the_schema_is_in_the_sheet_the_how_to_and_the_reader() {
    let schema = schema_fixture::schema().with_column(
        Column::text(
            "maintenance_owner",
            Sheet::Signals,
            14,
            20,
            "who looks after the tag",
        )
        .from_list(AllowedSource::None)
        .describe(Group::What, "Maintenance owner", "anna", Required::Never),
    );
    let mut rows = sample();
    rows[0].set_cell("maintenance_owner", "anna".into());
    let bytes = write_xlsx_with(&schema, &rows, &allowed()).unwrap();
    let strings = part(&bytes, "xl/sharedStrings.xml");
    assert!(strings.contains("Maintenance owner"));
    assert!(strings.contains("Maintenance owner: Who looks after the tag"));
    // One column more on the sheet, and the filter covers it.
    let tags = part(&bytes, "xl/worksheets/sheet2.xml");
    assert!(
        tags.contains("<autoFilter ref=\"A3:Q9\""),
        "{}",
        tags.split("<autoFilter").nth(1).unwrap_or("")
    );
    let back = read_xlsx_with(&schema, &bytes).unwrap();
    assert_eq!(back[0].cell("maintenance_owner"), "anna");
    assert!(
        back[0].extra.is_empty(),
        "declared fields are named context cells, not unknown file columns"
    );
}

#[test]
fn the_how_to_comes_from_the_column_help_and_the_enums() {
    let strings = part(
        &write_xlsx(&schema_fixture::schema(), &[], &allowed()).unwrap(),
        "xl/sharedStrings.xml",
    );
    let schema = schema_fixture::schema();
    for column in schema.columns() {
        if column.group == Group::Technical || column.group == Group::Decide {
            continue;
        }
        // The first letter is capitalised in the sheet.
        assert!(
            strings.contains(&column.description[1..]),
            "{} is not in the how-to",
            column.name
        );
    }
    for status in MappingStatus::ALL {
        assert!(strings.contains(status.plain_description()), "{status:?}");
    }
    assert!(strings.contains("Your decision for this tag: Yes, No or Not sure."));
    assert!(
        !strings.contains("One of:"),
        "no repeated lists in the help"
    );
    assert!(!strings.contains("(isa"), "plain words, no standard codes");
}

#[test]
fn errors_are_plain() {
    assert!(matches!(
        read_xlsx(&schema_fixture::schema(), b"device,address\n"),
        Err(MappingXlsxError::NotWorkbook(_))
    ));
    let bytes = write_xlsx(&schema_fixture::schema(), &[], &AllowedValues::default()).unwrap();
    assert!(read_xlsx(&schema_fixture::schema(), &bytes).is_ok());
    // A workbook without the hidden sheet cannot tell which tags are real.
    let mut book = Workbook::new();
    book.add_worksheet().set_name("Tags").unwrap();
    let error = read_xlsx(&schema_fixture::schema(), &book.save_to_buffer().unwrap()).unwrap_err();
    assert!(
        error.to_string().contains("no `Technical` sheet"),
        "{error}"
    );
}

/// The text of the cell under `header` for the tag whose PLC tag is `tag`, on the Tags sheet.
fn tag_cell(bytes: &[u8], tag: &str, header: &str) -> String {
    let rows = sheet_rows(bytes, "Tags");
    let head = rows
        .iter()
        .position(|r| r.iter().any(|c| c == "PLC tag"))
        .unwrap();
    let at = rows[head].iter().position(|c| c == header).unwrap();
    let row = rows.iter().skip(head + 1).find(|r| r[0] == tag).unwrap();
    row.get(at).cloned().unwrap_or_default()
}

/// Where a header sits on the Tags sheet: `(sheet row index, column)`, zero-based.
fn header_at(bytes: &[u8], header: &str) -> (u32, u16) {
    let rows = sheet_rows(bytes, "Tags");
    let head = rows
        .iter()
        .position(|r| r.iter().any(|c| c == "PLC tag"))
        .unwrap();
    let col = rows[head].iter().position(|c| c == header).unwrap();
    (u32::try_from(head).unwrap(), u16::try_from(col).unwrap())
}

#[test]
fn signal_unit_and_batch_tag_are_shown_in_words_and_stored_as_codes() {
    let mut rows = sample();
    rows[0].signal = "current-phase".into();
    rows[0].uom = "degC".into();
    rows[0].set_cell("batch_role", "unit_procedure".into());
    let bytes = write_xlsx(&schema_fixture::schema(), &rows, &allowed()).unwrap();
    assert_eq!(tag_cell(&bytes, "A", "Signal"), "Current Phase");
    assert_eq!(tag_cell(&bytes, "A", "Eng. units"), "°C");
    assert_eq!(tag_cell(&bytes, "A", "Batch tag?"), "Unit procedure");
    // A row that says nothing stays blank.
    assert_eq!(tag_cell(&bytes, "B", "Batch tag?"), "");
    let back = read_xlsx(&schema_fixture::schema(), &bytes).unwrap();
    assert_eq!(back[0].signal, "current-phase");
    assert_eq!(back[0].uom, "degC");
    assert_eq!(back[0].cell("batch_role"), "unit_procedure");
    assert_eq!(back[1].cell("batch_role"), "");
}

#[test]
fn what_an_engineer_types_is_read_as_the_code_and_unknown_text_is_kept() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let (signal_row, signal_col) = header_at(&bytes, "Signal");
    let (_, units_col) = header_at(&bytes, "Eng. units");
    let (_, batch_col) = header_at(&bytes, "Batch tag?");
    let edit = |row: u32, col: u16, text: &'static str| ("Tags", signal_row + row, col, text);
    let changed = edited(
        &bytes,
        &[
            // Under the header comes the example row, then the tags A, B, ...
            edit(2, signal_col, "Tank Level High"),
            edit(2, units_col, "°C"),
            edit(2, batch_col, "batch id"),
            edit(3, units_col, "furlong"),
            edit(3, batch_col, "Moon phase"),
        ],
    );
    let back = read_xlsx(&schema_fixture::schema(), &changed).unwrap();
    let a = back.iter().find(|r| r.address == "nsu=x;s=A").unwrap();
    assert_eq!(a.signal, "tank-level-high");
    assert_eq!(a.uom, "degC");
    assert_eq!(a.cell("batch_role"), "batch_id");
    let b = back.iter().find(|r| r.address == "nsu=x;s=B").unwrap();
    assert_eq!(b.uom, "furlong");
    assert_eq!(
        b.cell("batch_role"),
        "Moon phase",
        "kept so the import can report it"
    );
}

#[test]
fn the_allowed_words_sheet_carries_the_units_table_the_reader_uses() {
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let words = sheet_rows(&bytes, "Allowed words");
    let at = words[0]
        .iter()
        .position(|c| c == "Eng. unit written as")
        .unwrap();
    assert_eq!(words[0][at + 1], "Kept in the file as");
    assert_eq!(words[1][at..=at + 1], ["°C", "degC"]);
    assert_eq!(words[2][at..=at + 1], ["m³/h", "m3/h"]);
    // A workbook is read with the table it carries, not a table the reader is given.
    let mut other = allowed();
    other.units = vec![Unit {
        code: "kelvin".into(),
        display: "K".into(),
        measures: None,
    }];
    let mut rows = sample();
    rows[0].uom = "kelvin".into();
    let bytes = write_xlsx(&schema_fixture::schema(), &rows, &other).unwrap();
    assert_eq!(tag_cell(&bytes, "A", "Eng. units"), "K");
    assert_eq!(
        read_xlsx(&schema_fixture::schema(), &bytes).unwrap()[0].uom,
        "kelvin"
    );
}

#[test]
fn confidence_is_a_locked_column_next_to_the_decision_with_the_reason_as_hover_text() {
    let mut rows = sample();
    "High".clone_into(&mut rows[0].confidence);
    "Everything matched.".clone_into(&mut rows[0].confidence_reason);
    let bytes = write_xlsx(&schema_fixture::schema(), &rows, &allowed()).unwrap();
    let sheet = sheet_rows(&bytes, "Tags");
    assert_eq!(sheet[2][2], "Confidence");
    assert_eq!(sheet[4][2], "High");
    assert_eq!(sheet[5][2], "", "a row with no confidence shows nothing");
    assert!(
        part(&bytes, "xl/comments1.xml").contains("Everything matched."),
        "the reason is the cell's hover text"
    );
    // It reads back, and the reason comes back with it from the Technical sheet.
    let back = read_xlsx(&schema_fixture::schema(), &bytes).unwrap();
    assert_eq!(back[0].confidence, "High");
    assert_eq!(back[0].confidence_reason, "Everything matched.");
}

#[test]
fn the_how_to_explains_the_filter_and_fill_down_tip() {
    let strings = part(
        &write_xlsx(&schema_fixture::schema(), &[], &allowed()).unwrap(),
        "xl/sharedStrings.xml",
    );
    assert!(
        strings.contains("Ctrl+D") && strings.contains("keep only High"),
        "{strings}"
    );
    assert!(strings.contains("Equipment summary sheet"), "{strings}");
}

#[test]
fn the_equipment_summary_has_one_row_per_machine() {
    let mut rows = sample();
    "High".clone_into(&mut rows[0].confidence);
    "Low".clone_into(&mut rows[1].confidence);
    let bytes = write_xlsx(&schema_fixture::schema(), &rows, &allowed()).unwrap();
    let sheet = sheet_rows(&bytes, "Equipment summary");
    assert_eq!(
        sheet[1],
        [
            "Equipment",
            "Area",
            "Process unit",
            "Machine type",
            "Signals",
            "Confidence of its signals",
            "Use it?",
            "Site",
            "Device",
            "Check"
        ]
    );
    // tk-201 (two signals) and pump-1 (a Not sure and a No row: one machine). The tag with no
    // equipment is on none.
    assert_eq!(sheet.len(), 4, "{sheet:?}");
    assert_eq!(
        sheet[2],
        [
            "tk-201",
            "salts",
            "u200",
            "tank",
            "2",
            "High 1 \u{b7} Low 1",
            "Not sure",
            "pbg",
            "opc-plc",
            ""
        ]
    );
    assert_eq!(sheet[3][..3], ["pump-1", "salts", "u200"]);
    assert_eq!(sheet[3][4], "2");
}

#[test]
fn a_yes_or_no_on_a_machine_answers_its_signals_that_are_still_not_sure() {
    let mut rows = sample();
    // A is a Yes already; B is suggested as No; C is Not sure; D is a No already.
    "Suggest No: Looks like a counter, not a process signal.".clone_into(&mut rows[1].reason);
    let schema = schema_fixture::schema();
    let bytes = write_xlsx(&schema_fixture::schema(), &rows, &allowed()).unwrap();
    // Yes for tk-201: A keeps its own answer, B is held back; No for pump-1 in u200: C is declined.
    let back = read_workbook(
        &schema,
        &edited(
            &bytes,
            &[
                ("Equipment summary", 2, 6, "Yes"),
                ("Equipment summary", 3, 6, "No"),
            ],
        ),
    )
    .unwrap();
    assert_eq!(
        back.bulk,
        EquipmentAnswers {
            approved: 0,
            declined: 1,
            held_back: 1,
            answered: 2,
            unmatched: Vec::new(),
        }
    );
    assert_eq!(back.rows[0].status, "confirmed");
    assert_eq!(back.rows[1].status, "suggested");
    assert!(back.rows[1].reason.starts_with("Suggest No:"));
    assert_eq!(back.rows[2].status, "ignore");
    assert_eq!(back.rows[2].reason, DECLINED_VIA);
    assert_eq!(back.rows[3].status, "ignore");
    // Without a suggested No the Yes approves, and records how.
    let mut plain = sample();
    "".clone_into(&mut plain[1].reason);
    let bytes = write_xlsx(&schema_fixture::schema(), &plain, &allowed()).unwrap();
    let back = read_workbook(
        &schema,
        &edited(&bytes, &[("Equipment summary", 2, 6, "Yes")]),
    )
    .unwrap();
    assert_eq!(back.bulk.approved, 1);
    assert_eq!(back.rows[1].status, "confirmed");
    assert_eq!(back.rows[1].reason, APPROVED_VIA);
    // An answer that is not Yes, No or Not sure is refused with its row.
    let error = read_workbook(
        &schema,
        &edited(&bytes, &[("Equipment summary", 2, 6, "maybe")]),
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("row 3") && error.contains("maybe"),
        "{error}"
    );
}

#[test]
fn spellings_of_one_machine_are_one_summary_row_and_sites_stay_apart() {
    let mut rows = sample();
    // The same tank typed another way, and a tank of that name at another site.
    "TK 201".clone_into(&mut rows[1].equipment);
    rows[1].set_cell("area", "Salts".into());
    rows[3].set_cell("site", "ber".into());
    "tk-201".clone_into(&mut rows[3].equipment);
    rows[3].set_cell("unit", "u200".into());
    let bytes = write_xlsx(&schema_fixture::schema(), &rows, &allowed()).unwrap();
    let sheet = sheet_rows(&bytes, "Equipment summary");
    assert_eq!(sheet[1][7], "Site", "{sheet:?}");
    let machines: Vec<_> = sheet[2..]
        .iter()
        .map(|r| (r[0].as_str(), r[4].as_str(), r[7].as_str()))
        .collect();
    assert_eq!(
        machines,
        [
            ("tk-201", "2", "pbg"),
            ("pump-1", "1", "pbg"),
            ("tk-201", "1", "ber")
        ]
    );
    // A Yes for the tank at pbg answers both spellings there, and nothing at ber.
    let back = read_workbook(
        &schema_fixture::schema(),
        &edited(&bytes, &[("Equipment summary", 2, 6, "Yes")]),
    )
    .unwrap();
    assert_eq!(back.rows[1].status, "confirmed", "{:?}", back.rows[1]);
    assert_eq!(back.rows[3].status, "ignore");
}

#[test]
fn a_yes_on_a_conflicted_machine_reaches_all_its_signals() {
    let mut rows = sample();
    // Rows 1 and 2 are tk-201 in two places; both are Not sure.
    "suggested".clone_into(&mut rows[0].status);
    rows[1].set_cell("unit", "u300".into());
    "".clone_into(&mut rows[1].reason);
    let bytes = write_xlsx(&schema_fixture::schema(), &rows, &allowed()).unwrap();
    let sheet = sheet_rows(&bytes, "Equipment summary");
    assert_eq!(sheet[2][2], "u200 / u300", "{sheet:?}");
    assert_eq!(sheet[2][9], "\u{26a0} Rows disagree on: Process unit");
    let back = read_workbook(
        &schema_fixture::schema(),
        &edited(&bytes, &[("Equipment summary", 2, 6, "Yes")]),
    )
    .unwrap();
    assert_eq!(back.bulk.approved, 2, "{:?}", back.bulk);
    assert_eq!(back.rows[0].status, "confirmed");
    assert_eq!(back.rows[1].status, "confirmed");
}

#[test]
fn hidden_export_context_round_trips_even_without_tags_and_legacy_is_optional() {
    let schema = schema_fixture::schema();
    let metadata = kyubi_context::mapping_revision::ExportMetadata {
        base_digest: "none".into(),
        captured_at: "2026-11-02 23:00 UTC".into(),
    };
    let data = WorkbookData {
        export: Some(metadata.clone()),
        ..WorkbookData::default()
    };
    let bytes = write_workbook(&schema, &data, &allowed()).unwrap();
    assert_eq!(
        read_workbook(&schema, &bytes).unwrap().export,
        Some(metadata)
    );
    let legacy = write_workbook(&schema, &WorkbookData::default(), &allowed()).unwrap();
    assert!(read_workbook(&schema, &legacy).unwrap().export.is_none());
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;

#[test]
fn a_workbook_from_an_earlier_development_version_is_refused() {
    let mut book = Workbook::new();
    for name in ["Instructions", "Tags", "Technical"] {
        book.add_worksheet().set_name(name).unwrap();
    }
    let error = read_xlsx(&schema_fixture::schema(), &book.save_to_buffer().unwrap()).unwrap_err();
    assert!(matches!(error, MappingXlsxError::Obsolete), "{error}");
    assert!(
        error.to_string().contains("export the mapping again"),
        "{error}"
    );
}

#[test]
fn a_hostile_workbook_is_refused_never_a_panic() {
    // A workbook is a zip of XML parts: damaged, cut short or padded, it is refused with a reason.
    let seed = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let rows = sample().len();
    kyubi_clr::proof::hostile_bytes(&[seed], |bytes| {
        read_xlsx(&schema_fixture::schema(), bytes).map_or(true, |back| back.len() <= rows * 4 + 16)
    })
    .unwrap();
}

#[test]
fn sheets_read_apart_from_the_file_give_the_same_workbook() {
    use kyubi_mapping_xlsx::{read_workbook_sheets, sheets::Sheets};
    let bytes = write_xlsx(&schema_fixture::schema(), &sample(), &allowed()).unwrap();
    let direct = read_workbook(&schema_fixture::schema(), &bytes).unwrap();
    // Opened in one place, carried as bytes, read by the schema in another.
    let carried = Sheets::from_bytes(&Sheets::open(&bytes).unwrap().to_bytes()).unwrap();
    assert_eq!(
        read_workbook_sheets(&schema_fixture::schema(), carried).unwrap(),
        direct
    );
    // Carried bytes that are not sheets are refused.
    for bad in [
        &b"not json"[..],
        b"[{\"name\":1}]",
        b"[{\"name\":\"a\",\"rows\":[[{\"x\":1}]]}]",
    ] {
        assert!(Sheets::from_bytes(bad).is_err());
    }
}
