//! CLI-compatible entry to the one shared package qualification runner.
#[tokio::test]
#[ignore = "driven by tools/smoke/run.py"]
async fn installed_packages_pass_the_same_capability_and_wal_rate_contract() {
    let file = std::env::var_os("KYUBI_SOURCE_CONFORMANCE_CASES")
        .expect("qualification driver must provide KYUBI_SOURCE_CONFORMANCE_CASES");
    kyubi_source_conformance::conformance::qualify_cases(
        &std::fs::read(file).expect("fixture case file"),
    )
    .await;
}
