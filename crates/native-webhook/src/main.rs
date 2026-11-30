//! The JSON HTTP sink: every record as the CLR writer's message under its `format`.
fn backend<'a>(
    _: &'a kyubi_sql_sink::Documents<'a>,
    _: Option<&'a kyubi_sql_sink::profile::SqlPlan>,
) -> Box<dyn kyubi_sink_process::server::Backend + 'a> {
    Box::new(native_webhook::Native::default())
}
fn main() -> std::process::ExitCode {
    if kyubi_sql_sink::profile::run_cli(
        &native_webhook::DOCUMENTS,
        include_str!("../../../connectors/native-webhook/policy.toml"),
        backend,
    )
    .is_ok()
    {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("Destination stopped; inspect the fixed package outcome");
        std::process::ExitCode::FAILURE
    }
}
