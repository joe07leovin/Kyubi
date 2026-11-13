//! Every reader runs the same unchanged names contract.
#[test]
fn read_only_names_contract() -> Result<(), String> {
    kyubi_names::conformance::contract(kyubi_names::conformance::Fixture {
        executable: env!("CARGO_BIN_EXE_template-names"),
        manifest: template_names::manifest,
        extract: template_names::extract,
        limits: template_names::limits()?,
        original: include_str!("../../../connectors/template-names/sample.tsv"),
        name: "Pump_Flow_PV",
        vanished: include_str!("../../../connectors/template-names/vanished.tsv"),
    })
}
