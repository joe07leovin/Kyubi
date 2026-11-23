//! Native installed destination entry point.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: native_sqlserver::manifest,
        runtime: kyubi_package::Runtime::Threads(threads),
        stop: kyubi_package::Stop::Withheld(
            "Destination stopped; inspect the fixed package outcome",
        ),
        serve: |args: Vec<String>| async move {
            if !args.is_empty() {
                return Err("Unexpected package arguments".into());
            }
            kyubi_sink_process::server::serve(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &mut kyubi_sql_sink::Sql::<native_sqlserver::Sqlserver>::new(
                    &native_sqlserver::DOCUMENTS,
                ),
                native_sqlserver::DOCUMENTS.delivery()?,
            )
            .await
            .map_err(|_| "Destination session failed".into())
        },
    })
}

/// The worker threads the package's policy gives it.
fn threads() -> Result<usize, String> {
    let policy: serde_json::Value = serde_json::to_value(
        kyubi_sql_sink::policy(include_str!(
            "../../../connectors/native-sqlserver/policy.toml"
        ))
        .map_err(|_| "Invalid policy")?,
    )
    .map_err(|_| "Invalid policy")?;
    usize::try_from(
        policy["runtime_threads"]
            .as_u64()
            .ok_or("Missing thread budget")?,
    )
    .map_err(|_| "Invalid thread budget".into())
}
