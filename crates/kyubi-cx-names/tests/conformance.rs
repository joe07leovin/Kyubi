//! Every reader runs the same unchanged names contract.
#[test]
fn read_only_names_contract() -> Result<(), String> {
    kyubi_names::conformance::contract(kyubi_names::conformance::Fixture {
        executable: env!("CARGO_BIN_EXE_kyubi-cx-names"),
        manifest: kyubi_cx_names::manifest,
        extract: kyubi_cx_names::extract,
        limits: kyubi_cx_names::limits()?,
        original: include_str!("../../../connectors/kyubi-cx-names/sample.tsv"),
        name: "FeedFlow",
        vanished: include_str!("../../../connectors/kyubi-cx-names/vanished.tsv"),
    })
}
