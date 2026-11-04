//! Property tests for the mapping import rules (ADR 0009): a valid file has no problems, and any
//! single broken rule gives exactly that problem.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use selvedge_core::{
    ChannelAddress, DeviceId, Isa95Segment, MappingProblemKind, PayloadEncoding, Protocol,
    RawMappingRow, SourceChannel, Standards, check_mapping,
};

fn channels(n: usize) -> Vec<SourceChannel> {
    (0..n)
        .map(|i| SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            protocol: Protocol::OpcUa,
            address: ChannelAddress::new(format!("ns=2;s=T{i}")).unwrap(),
            encoding: PayloadEncoding::OpcUaBinary,
        })
        .collect()
}

/// A valid file over `n` channels; every path is distinct, no batch roles.
fn valid_rows(n: usize) -> Vec<RawMappingRow> {
    (0..n)
        .map(|i| RawMappingRow {
            row: i + 2,
            device: "plc".into(),
            address: format!("ns=2;s=T{i}"),
            site: "pbg".into(),
            area: "salts".into(),
            unit: format!("u{}", i % 3),
            equipment: "tk".into(),
            signal: format!("s{i}"),
            ..RawMappingRow::default()
        })
        .collect()
}

fn enterprise() -> Isa95Segment {
    Isa95Segment::new("gis").unwrap()
}

proptest! {
    #[test]
    fn a_valid_file_has_no_problems(n in 0usize..40) {
        let got = check_mapping(&Standards::all(), &enterprise(), &channels(n), &valid_rows(n));
        prop_assert_eq!(got.unwrap().len(), n);
    }

    #[test]
    fn one_broken_rule_gives_exactly_that_problem(
        n in 2usize..30,
        victim in any::<prop::sample::Index>(),
        rule in 0usize..8,
    ) {
        let mut rows = valid_rows(n);
        let i = 1 + victim.index(n - 1); // never row 0, so a duplicate has an earlier row
        let first_row = rows[0].row;
        let expected = match rule {
            0 => {
                rows[i].unit.clear();
                MappingProblemKind::Empty { field: "unit" }
            }
            1 => {
                rows[i].equipment = "!!".into();
                MappingProblemKind::InvalidName {
                    value: "!!".into(),
                    suggestion: None,
                }
            }
            2 => {
                rows[i].min = "5".into();
                rows[i].max = "1".into();
                MappingProblemKind::RangeInverted { min: 5.0, max: 1.0 }
            }
            3 => {
                rows[i].batch_role = "step".into();
                MappingProblemKind::UnknownBatchRole { value: "step".into() }
            }
            4 => {
                rows[i].address = "ns=2;s=Gone".into();
                MappingProblemKind::ChannelNotConfigured
            }
            5 => {
                rows[i].address = rows[0].address.clone();
                MappingProblemKind::ChannelReused { first_row }
            }
            6 => {
                rows[i].unit = rows[0].unit.clone();
                rows[i].signal = rows[0].signal.clone();
                MappingProblemKind::PathReused {
                    path: "gis/pbg/salts/".to_owned()
                        + &rows[0].unit + "/tk/" + &rows[0].signal,
                    first_row,
                }
            }
            _ => {
                rows[i].min = "x".into();
                MappingProblemKind::NotANumber { field: "min", value: "x".into() }
            }
        };
        let problems = check_mapping(&Standards::all(), &enterprise(), &channels(n), &rows).unwrap_err();
        prop_assert_eq!(problems.len(), 1, "{:?}", problems);
        prop_assert_eq!(problems[0].row, rows[i].row);
        prop_assert_eq!(&problems[0].kind, &expected);
    }
}
