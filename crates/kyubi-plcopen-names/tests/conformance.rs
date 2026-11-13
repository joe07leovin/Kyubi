//! Every reader runs the same unchanged names contract.
#[test]
fn read_only_names_contract() -> Result<(), String> {
    kyubi_names::conformance::contract(kyubi_names::conformance::Fixture {
        executable: env!("CARGO_BIN_EXE_kyubi-plcopen-names"),
        manifest: kyubi_plcopen_names::manifest,
        extract: kyubi_plcopen_names::extract,
        limits: kyubi_plcopen_names::limits()?,
        original: include_str!("../../../connectors/kyubi-plcopen-names/sample.xml"),
        name: "FeedFlow",
        vanished: include_str!("../../../connectors/kyubi-plcopen-names/vanished.xml"),
    })
}
