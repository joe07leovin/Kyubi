//! Native installed destination entry point.
fn main() -> std::process::ExitCode {
    let result = run();
    if result.is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("Destination stopped; inspect the fixed package outcome");
        std::process::ExitCode::FAILURE
    }
}
fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--poll-source") {
        return kyubi_sql_sink::source::command::<native_sqlserver::Sqlserver>(&args[1..]);
    }
    if kyubi_sql_sink::source::fixture_mode() {
        return kyubi_sql_sink::source::command::<native_sqlserver::Sqlserver>(&args);
    }

    if args.first().is_some_and(|a| a == "--package-manifest") {
        if args.len() != 4 {
            return Err("Expected artifact, fingerprint and length".into());
        }
        let manifest = native_sqlserver::manifest(
            args[1].clone(),
            args[2].clone(),
            args[3].parse().map_err(|_| "Invalid length")?,
        )?;
        print!(
            "{}",
            toml::to_string(&manifest).map_err(|_| "Cannot encode manifest")?
        );
        return Ok(());
    }
    if !args.is_empty() {
        return Err("Unexpected package arguments".into());
    }
    let policy: serde_json::Value = serde_json::to_value(
        kyubi_sink_process::data::toml::<toml::Value>(
            "policy.toml",
            include_str!("../../../connectors/native-sqlserver/policy.toml"),
        )
        .map_err(|_| "Invalid policy")?,
    )
    .map_err(|_| "Invalid policy")?;
    let threads = usize::try_from(
        policy["runtime_threads"]
            .as_u64()
            .ok_or("Missing thread budget")?,
    )
    .map_err(|_| "Invalid thread budget")?;
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads)
        .enable_all()
        .build()
        .map_err(|_| "Cannot start runtime")?
        .block_on(async {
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
        })
}
