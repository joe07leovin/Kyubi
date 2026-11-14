//! Existing generic sink with optional reviewed data profile.
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--poll-source") {
        return kyubi_sql_sink::source::command::<native_mysql::Mysql>(&args[1..]).map_or_else(
            |_| std::process::ExitCode::FAILURE,
            |_| std::process::ExitCode::SUCCESS,
        );
    }
    if kyubi_sql_sink::source::fixture_mode() {
        return kyubi_sql_sink::source::command::<native_mysql::Mysql>(&args).map_or_else(
            |_| std::process::ExitCode::FAILURE,
            |_| std::process::ExitCode::SUCCESS,
        );
    }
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
