//! Property tests for the mapping import rules (ADR 0009): a valid file has no problems, and any
//! single broken rule gives exactly that problem.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used)]

use kyubi_context::context_mapping::check;
use kyubi_context::{MappingProblemKind, RawMappingRow};
use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
use proptest::prelude::*;

fn channels(n: usize) -> Vec<SourceChannel> {
    (0..n)
        .map(|i| SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new(format!("ns=2;s=T{i}")).unwrap(),
            encoding: PayloadEncoding::Bytes,
        })
        .collect()
}

/// A valid file over `n` channels; every path is distinct, no batch roles.
fn valid_rows(n: usize) -> Vec<RawMappingRow> {
    (0..n)
        .map(|i| {
            RawMappingRow {
                row: i + 2,
                device: "plc".into(),
                address: format!("ns=2;s=T{i}"),
                status: "confirmed".into(),
                equipment: "tk".into(),
                signal: format!("s{i}"),
                ..RawMappingRow::default()
            }
            .with_cells([
                ("site", "pbg".into()),
                ("area", "salts".into()),
                ("unit", format!("u{}", i % 3)),
            ])
        })
        .collect()
}

proptest! {
    #[test]
    fn a_valid_file_has_no_problems(n in 0usize..40) {
        let got = check(&schema_fixture::engine(&["isa95-isa88"]), &channels(n), &valid_rows(n));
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
        let expected_field = match rule {
            0 => { rows[i].set_cell("unit", String::new()); "unit" },
            1 => { rows[i].equipment = "!!".into(); "equipment" },
            2 => { rows[i].min = "5".into(); rows[i].max = "1".into(); "range" },
            3 => { rows[i].set_cell("batch_role", "step".into()); "batch_role" },
            4 => { rows[i].address = "ns=2;s=Gone".into(); "address" },
            5 => { rows[i].address = rows[0].address.clone(); "address" },
            6 => { let parent = rows[0].cell("unit").to_owned(); rows[i].set_cell("unit", parent); rows[i].signal = rows[0].signal.clone(); "path" },
            _ => { rows[i].min = "x".into(); "min" },
        };
        let problems = check(&schema_fixture::engine(&["isa95-isa88"]), &channels(n), &rows).unwrap_err();
        prop_assert_eq!(problems.len(), 1, "{:?}", problems);
        prop_assert_eq!(problems[0].row, rows[i].row);
        prop_assert!(matches!(&problems[0].kind, MappingProblemKind::Context { field, .. } if field == expected_field), "unexpected validation field: {:?}", problems[0]);
    }
}

#[path = "support/schema.rs"]
mod schema_fixture;
