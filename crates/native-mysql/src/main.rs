//! Existing generic sink with optional reviewed data profile.
fn main() -> std::process::ExitCode {
    if kyubi_sql_sink::profile::run_cli(
        &native_mysql::DOCUMENTS,
        include_str!("../../../connectors/native-mysql/policy.toml"),
        kyubi_sql_sink::profile::backend::<native_mysql::Mysql>,
    )
    .is_ok()
    {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("Destination stopped; inspect the fixed package outcome");
        std::process::ExitCode::FAILURE
    }
}
