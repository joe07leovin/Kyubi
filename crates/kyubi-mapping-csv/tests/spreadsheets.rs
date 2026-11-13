//! Files as Excel and LibreOffice save them read back, and a written file round-trips.

use kyubi_context::mapping_rules::RawMappingRow;
use kyubi_context::mapping_schema::{AllowedSource, Column, MappingSchema, Sheet};
use kyubi_mapping_csv::{
    MappingCsvError, read_mapping, read_mapping_with, write_mapping, write_mapping_with,
};
use proptest::prelude::*;

fn tank() -> RawMappingRow {
    RawMappingRow {
        row: 2,
        device: "plc-salts-01".into(),
        address: "ns=3;s=TK201.Level".into(),
        equipment: "tk-201".into(),
        signal: "level".into(),
        uom: "m3/h".into(),
        uom_ucum: "m3/h".into(),
        min: "0".into(),
        max: "12.5".into(),
        // A file from before the ontology columns reads them as empty.
        ..RawMappingRow::default()
    }
    .with_cells([
        ("site", "pbg".into()),
        ("area", "salts".into()),
        ("unit", "u200".into()),
        ("batch_role", "phase".into()),
    ])
}

#[test]
fn excel_semicolon_utf8_with_bom_and_crlf() {
    let file = "\u{feff}device;address;site;area;unit;equipment;signal;uom;uom_ucum;min;max;batch_role\r\n\
        plc-salts-01;ns=3;s=TK201.Level;pbg;salts;u200;tk-201;level;m3/h;m3/h;0;12,5;phase\r\n";
    // The address holds `;`, so Excel would have quoted it.
    let file = file.replace("ns=3;s=TK201.Level", "\"ns=3;s=TK201.Level\"");
    assert_eq!(
        read_mapping(&schema_fixture::schema(), file.as_bytes()).unwrap(),
        [tank()]
    );
}

#[test]
fn libreoffice_quoted_text_and_trailing_empty_rows() {
    let file = "\"device\",\"address\",\"site\",\"area\",\"unit\",\"equipment\",\"signal\",\"uom\",\"uom_ucum\",\"min\",\"max\",\"batch_role\"\n\
        \"plc-salts-01\",\"ns=3;s=TK201.Level\",\"pbg\",\"salts\",\"u200\",\"tk-201\",\"level\",\"m3/h\",\"m3/h\",0,12.5,\"phase\"\n\
        ,,,,,,,,,,,\n";
    assert_eq!(
        read_mapping(&schema_fixture::schema(), file.as_bytes()).unwrap(),
        [tank()]
    );
}

#[test]
fn tab_separated_and_lf_only() {
    let file = "device\taddress\tmax\nplc\ta\t1,5\n";
    let rows = read_mapping(&schema_fixture::schema(), file.as_bytes()).unwrap();
    assert_eq!(
        (rows[0].address.as_str(), rows[0].max.as_str()),
        ("a", "1.5")
    );
}

#[test]
fn write_then_read_returns_the_same_rows() {
    // A written file starts with the schema version row, so its header is row 2.
    let mut first = tank();
    first.row = 3;
    let mut second = tank();
    second.row = 4;
    second.address = "ns=3;s=\"odd, name\"\nline two".into();
    let rows = [first, second];
    assert_eq!(
        read_mapping(
            &schema_fixture::schema(),
            &write_mapping(&schema_fixture::schema(), &rows).unwrap()
        )
        .unwrap(),
        rows
    );
}

fn cell() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9äø=;,\" .\n/-]{0,12}".prop_map(|s| s.trim().to_owned())
}

proptest! {
    #[test]
    fn any_rows_round_trip(cells in proptest::collection::vec(proptest::collection::vec(cell(), 22), 0..8)) {
        let rows: Vec<RawMappingRow> = cells
            .into_iter()
            .enumerate()
            .map(|(i, c)| RawMappingRow {
slot_aliases: Default::default(),
                row: i + 3,
                device: format!("d{}", c[0]),
                address: c[1].clone(),
                equipment: c[5].clone(),
                signal: c[6].clone(),
                uom: c[7].clone(),
                uom_ucum: c[8].clone(),
                min: c[9].replace(',', "").trim().to_owned(),
                max: c[10].replace(',', "").trim().to_owned(),
                status: c[12].clone(),
                display_name: c[13].clone(),
                tag_name: String::new(),
                equipment_class: c[14].clone(),
                signal_property: c[15].clone(),
                reason: c[16].clone(),
                guessed: c[17].clone(),
                not_found: c[18].clone(),
                confidence: c[20].clone(),
                confidence_reason: c[21].clone(),
                cells: Default::default(),
        extra: Vec::new(),
            }.with_cells([("site", c[2].clone()), ("area", c[3].clone()), ("unit", c[4].clone()), ("batch_role", c[11].clone()), ("instrument_tag",c[19].clone())]))
            .collect();
        prop_assert_eq!(read_mapping(&schema_fixture::schema(), &write_mapping(&schema_fixture::schema(), &rows).unwrap()).unwrap(), rows);
    }
}

#[test]
fn the_ontology_columns_round_trip() {
    let row = RawMappingRow {
        status: "confirmed".into(),
        display_name: "TK 201 Füllstand".into(),
        equipment_class: "tank".into(),
        signal_property: "level".into(),
        reason: "BadSecurityModeInsufficient".into(),
        guessed: String::new(),
        not_found: String::new(),
        confidence: String::new(),
        confidence_reason: String::new(),
        row: 3,
        ..tank()
    };
    let rows = [row];
    assert_eq!(
        read_mapping(
            &schema_fixture::schema(),
            &write_mapping(&schema_fixture::schema(), &rows).unwrap()
        )
        .unwrap(),
        rows
    );
}

#[test]
fn the_schema_version_is_written_and_a_file_without_one_is_still_read() {
    let written =
        String::from_utf8(write_mapping(&schema_fixture::schema(), &[tank()]).unwrap()).unwrap();
    assert!(
        written.starts_with("\u{feff}kyubi_mapping_schema,1.1\r\ndevice,address,"),
        "{written}"
    );
    // The same file with the version row removed (an older file) reads as the current version.
    let without = written.replacen("kyubi_mapping_schema,1.1\r\n", "", 1);
    let mut expected = tank();
    expected.row = 2;
    assert_eq!(
        read_mapping(&schema_fixture::schema(), without.as_bytes()).unwrap(),
        [expected]
    );
}

#[test]
fn an_unknown_major_version_is_refused_and_a_newer_minor_is_read() {
    let file =
        |version: &str| format!("kyubi_mapping_schema;{version};;\r\ndevice;address\r\nplc;a\r\n");
    let error = read_mapping(&schema_fixture::schema(), file("2.0").as_bytes()).unwrap_err();
    assert!(matches!(error, MappingCsvError::Schema(_)));
    let message = error.to_string();
    assert!(
        message.contains("version 2.0") && message.contains("reads version 1.x"),
        "{message}"
    );
    assert_eq!(
        read_mapping(&schema_fixture::schema(), file("1.7").as_bytes())
            .unwrap()
            .len(),
        1
    );
    let unreadable = read_mapping(&schema_fixture::schema(), file("soon").as_bytes())
        .unwrap_err()
        .to_string();
    assert!(unreadable.contains("`soon`"), "{unreadable}");
    // Row numbers count the version row: the header is row 2, the first data row 3.
    assert_eq!(
        read_mapping(&schema_fixture::schema(), file("1.0").as_bytes()).unwrap()[0].row,
        3
    );
}

#[test]
fn extra_columns_survive_a_round_trip_in_the_files_order() {
    let file =
        "device,Plant note,address,status,owner\r\nplc,check me,a,confirmed,anna\r\nplc,,b,,\r\n";
    let rows = read_mapping(&schema_fixture::schema(), file.as_bytes()).unwrap();
    assert_eq!(
        rows[0].extra,
        [
            ("Plant note".to_owned(), "check me".to_owned()),
            ("owner".to_owned(), "anna".to_owned())
        ]
    );
    let again =
        String::from_utf8(write_mapping(&schema_fixture::schema(), &rows).unwrap()).unwrap();
    let mut lines = again.lines().skip(1);
    assert!(
        lines.next().unwrap().ends_with(
            ",reason,guessed,not_found,confidence,confidence_reason,tag_name,signal_sort,Plant note,owner"
        ),
        "{again}"
    );
    let second = lines.next().unwrap();
    assert!(second.ends_with(",check me,anna"), "{second}");
    // And once more: nothing is lost or reordered.
    let mut third = read_mapping(&schema_fixture::schema(), again.as_bytes()).unwrap();
    for (row, original) in third.iter_mut().zip(&rows) {
        row.row = original.row;
    }
    assert_eq!(third, rows);
}

#[test]
fn a_column_added_to_the_schema_is_written_and_read_in_csv() {
    let schema = schema_fixture::schema().with_column(
        Column::text(
            "maintenance_owner",
            Sheet::Signals,
            15,
            20,
            "who looks after the tag",
        )
        .from_list(AllowedSource::None),
    );
    let mut row = tank();
    row.row = 3;
    row.set_cell("maintenance_owner", "anna".into());
    let bytes = write_mapping_with(&schema, &[row.clone()]).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(
        text.lines().nth(1).unwrap().ends_with(
            ",reason,guessed,not_found,confidence,confidence_reason,tag_name,signal_sort,maintenance_owner"
        ),
        "{text}"
    );
    assert_eq!(read_mapping_with(&schema, &bytes).unwrap(), [row.clone()]);
    // A reader without it keeps the column as an extra one.
    let plain = read_mapping(&schema_fixture::schema(), &bytes).unwrap();
    assert_eq!(plain[0].cell("maintenance_owner"), "anna");
}

#[test]
fn selected_numeric_columns_and_unselected_cells_roundtrip_without_loss() {
    use kyubi_context::mapping_schema::SchemaVersion;
    let schema = MappingSchema::new(
        SchemaVersion::CURRENT,
        vec![
            Column::text("device", Sheet::Signals, 0, 10, "identity"),
            Column::text("address", Sheet::Signals, 1, 10, "identity"),
            Column::text("status", Sheet::Signals, 2, 10, "review"),
            Column::text("threshold", Sheet::Signals, 3, 10, "company number").number(),
        ],
    );
    let rows = read_mapping_with(
        &schema,
        b"device;address;status;threshold;site\nd;a;confirmed;12,5;Legacy Site\n",
    )
    .unwrap();
    assert_eq!(rows[0].cell("threshold"), "12.5");
    assert_eq!(rows[0].cell("site"), "Legacy Site");
    let written = write_mapping_with(&schema, &rows).unwrap();
    let again = read_mapping_with(&schema, &written).unwrap();
    assert_eq!(again[0].cell("threshold"), "12.5");
    assert_eq!(again[0].cell("site"), "Legacy Site");
    assert!(again[0].extra.iter().any(|(name, _)| name == "site"));
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
