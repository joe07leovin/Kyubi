//! Gap causes' display text (hole 57): every cause is a row of `config/kinds.toml` and every row
//! is a cause, each with a published name and a screen word.
#![allow(clippy::unwrap_used, missing_docs)]
use kyubi_core::GapCause;
use kyubi_presentation::{GAP_CAUSES, gap_cause_name, gap_cause_word};

#[test]
fn every_cause_is_listed_in_the_kinds_table_and_every_row_is_a_cause() {
    let listed: Vec<u8> = GAP_CAUSES.iter().map(|r| r.0).collect();
    let known: Vec<u8> = (0..=u8::MAX)
        .filter_map(GapCause::from_code)
        .map(GapCause::code)
        .collect();
    assert_eq!(listed, known);
    for code in known {
        let cause = GapCause::from_code(code).unwrap();
        assert!(!gap_cause_name(cause).is_empty() && !gap_cause_word(cause).is_empty());
    }
    assert_eq!(
        (
            gap_cause_name(GapCause::DiskLow),
            gap_cause_word(GapCause::DiskLow)
        ),
        ("diskLow", "disk low")
    );
}
