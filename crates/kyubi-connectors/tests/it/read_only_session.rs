//! The read-only session cannot write (ADR 0008, "Read only", point 1).
//!
//! Each file in `tests/ui/` must fail to compile with the error in its
//! `.stderr` file. After a toolchain upgrade, regenerate them with
//! `TRYBUILD=overwrite cargo test -p kyubi-connectors --test main -- read_only_session::`
//! and review the diff: the error must still be the missing method or field.

#[test]
fn the_session_wrapper_offers_no_way_to_write() {
    trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
}
