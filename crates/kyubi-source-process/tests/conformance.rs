//! CLI-compatible entry to the one shared package qualification runner.
#[tokio::test]
async fn installed_packages_pass_the_same_capability_and_wal_rate_contract() {
    let Some(file) = std::env::var_os("KYUBI_SOURCE_CONFORMANCE_CASES") else {
        return;
    };
    kyubi_source_process::conformance::qualify_cases(
        &std::fs::read(file).expect("fixture case file"),
    )
    .await;
}
