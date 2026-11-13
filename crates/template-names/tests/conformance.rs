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

#[test]
fn renamed_template_is_an_installed_reader_without_shared_registration() -> Result<(), String> {
    fn manifest(
        path: String,
        hash: String,
        bytes: u64,
    ) -> Result<kyubi_core::adapter::AdapterManifest, String> {
        let mut manifest = template_names::manifest(path, hash, bytes)?;
        manifest.id = "copied-names".into();
        manifest.setup.id = manifest.id.clone();
        Ok(manifest)
    }
    let setup = include_str!("../../../connectors/template-names/setup.toml")
        .replace("template-names", "copied-names");
    kyubi_names::conformance::contract_with_data(
        kyubi_names::conformance::Fixture {
            executable: env!("CARGO_BIN_EXE_template-names"),
            manifest,
            extract: template_names::extract,
            limits: template_names::limits()?,
            original: include_str!("../../../connectors/template-names/sample.tsv"),
            name: "Pump_Flow_PV",
            vanished: include_str!("../../../connectors/template-names/vanished.tsv"),
        },
        &[("setup.toml", &setup)],
    )
}
