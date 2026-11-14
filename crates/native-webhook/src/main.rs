//! Existing JSON HTTP sink plus its generic SQL-over-HTTP profile choice.
fn backend<'a>(
    docs: &'a kyubi_sql_sink::Documents<'a>,
    plan: Option<&'a kyubi_sql_sink::profile::SqlPlan>,
) -> Box<dyn kyubi_sink_process::server::Backend + 'a> {
    if plan.is_some() {
        kyubi_sql_sink::profile::backend::<native_webhook::http_sql::HttpDatabase>(docs, plan)
    } else {
        Box::new(native_webhook::Native::default())
    }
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
