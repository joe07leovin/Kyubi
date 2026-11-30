//! The value-kind matrix (holes 55 and 58) through InfluxDB, as through every output: its own
//! writer writes every value kind into the field of its kind with its value exact (integers as
//! `i`, unsigned 64-bit as `u`, bytes as base64 text, JSON as text), and a value InfluxDB cannot
//! carry (NaN, infinity) is no value and a recorded loss, never a narrowed or invented number.
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_clr::output::Cell;
use kyubi_clr::{seal::Typed, writer::matrix};
use kyubi_core::testing::sample_log;
use std::collections::BTreeMap;

#[test]
fn every_value_kind_goes_out_in_its_own_field_as_its_write_profile_says() {
    let mut writer = native_influxdb::writer(&SetupDraft {
        adapter: "native-influxdb".into(),
        values: BTreeMap::new(),
    })
    .unwrap();
    writer.open(sample_log());
    let values: Vec<Typed> = matrix::json_values().into_iter().map(|(v, _)| v).collect();
    let batch = writer
        .rows(&matrix::readings(&sample_log(), &values))
        .unwrap();
    assert_eq!(batch.refused, None);
    assert_eq!(batch.items.len(), values.len(), "one row per value");
    for ((_, row), value) in batch.items.iter().zip(&values) {
        let written: Vec<(&str, &Cell)> = row
            .cells()
            .iter()
            .filter(|c| c.name().starts_with("value_") && c.name() != "value_kind")
            .filter(|c| !matches!(c.cell(), Cell::Null(_)))
            .map(|c| (c.name(), c.cell()))
            .collect();
        let lost = row.losses().iter().any(|l| l.field.starts_with("value"));
        let line = kyubi_clr::influx_line::write(row).unwrap();
        // The field each kind goes to, and how the line writes it (none: not carried).
        let want: Option<(&str, String)> = match value {
            Typed::Bool(v) => Some(("value_bool", format!("value_bool={v}"))),
            Typed::I8(v) => Some(("value_i64", format!("value_i64={v}i"))),
            Typed::U8(v) => Some(("value_i64", format!("value_i64={v}i"))),
            Typed::I16(v) => Some(("value_i64", format!("value_i64={v}i"))),
            Typed::U16(v) => Some(("value_i64", format!("value_i64={v}i"))),
            Typed::I32(v) => Some(("value_i64", format!("value_i64={v}i"))),
            Typed::U32(v) => Some(("value_i64", format!("value_i64={v}i"))),
            Typed::I64(v) => Some(("value_i64", format!("value_i64={v}i"))),
            Typed::U64(v) => Some(("value_u64", format!("value_u64={v}u"))),
            Typed::F32(v) if v.is_finite() => Some(("value_f64", format!("value_f64={v}"))),
            Typed::F64(v) if v.is_finite() => Some(("value_f64", format!("value_f64={v}"))),
            Typed::F32(_) | Typed::F64(_) => None,
            Typed::Utf8(_) | Typed::Json(_) => Some(("value_text", "value_text=\"".into())),
            Typed::Bytes(_) => Some(("value_bytes", "value_bytes=\"".into())),
        };
        let columns: Vec<&str> = written.iter().map(|(name, _)| *name).collect();
        match want {
            Some((column, written_as)) => {
                assert_eq!(columns, [column], "{value:?}");
                assert!(!lost, "{value:?}: {:?}", row.losses());
                assert!(line.contains(&written_as), "{value:?}: {line}");
                match (value, written[0].1) {
                    (Typed::Utf8(v) | Typed::Json(v), Cell::Text(t)) => assert_eq!(t, v),
                    (Typed::Bytes(b), Cell::Text(t)) => {
                        assert_eq!(t.len(), b.len().div_ceil(3) * 4, "{value:?}: base64");
                    }
                    (Typed::Utf8(_) | Typed::Json(_) | Typed::Bytes(_), other) => {
                        panic!("{value:?} written as {other:?}")
                    }
                    _ => {}
                }
            }
            None => {
                assert!(written.is_empty(), "{value:?} written as {written:?}");
                assert!(lost, "{value:?}: no loss recorded");
            }
        }
    }
}
