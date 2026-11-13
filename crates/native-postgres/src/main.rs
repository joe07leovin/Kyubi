//! Existing generic sink with optional reviewed data profile.
fn main() -> std::process::ExitCode {
    if kyubi_sql_sink::profile::run_cli(
        &native_postgres::DOCUMENTS,
        include_str!("../../../connectors/native-postgres/policy.toml"),
        kyubi_sql_sink::profile::backend::<native_postgres::Postgres>,
    )
    .is_ok()
    {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("Destination stopped; inspect the fixed package outcome");
        std::process::ExitCode::FAILURE
    }
}
