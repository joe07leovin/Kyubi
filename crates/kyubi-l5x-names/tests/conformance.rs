//! Every reader runs the same unchanged names contract.
#[test]
fn read_only_names_contract() -> Result<(), String> {
    kyubi_names::conformance::contract(kyubi_names::conformance::Fixture {
        executable: env!("CARGO_BIN_EXE_kyubi-l5x-names"),
        manifest: kyubi_l5x_names::manifest,
        extract: kyubi_l5x_names::extract,
        limits: kyubi_l5x_names::limits()?,
        original: include_str!("../../../connectors/kyubi-l5x-names/sample.xml"),
        name: "FeedFlow",
        vanished: include_str!("../../../connectors/kyubi-l5x-names/vanished.xml"),
    })
}
