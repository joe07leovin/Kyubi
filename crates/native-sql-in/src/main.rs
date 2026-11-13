//! Installed read-only polling source entry point.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--poll-source") {
        return kyubi_sql_sink::source::command::<native_postgres::Postgres>(&args[1..])
            .map_or_else(
                |_| std::process::ExitCode::FAILURE,
                |_| std::process::ExitCode::SUCCESS,
            );
    }

    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|arg| arg == "--package-manifest") {
            if args.len() != 4 {
                return Err("Expected artifact, fingerprint and length".into());
            }
            let manifest = native_sql_in::manifest(
                args[1].clone(),
                args[2].clone(),
                args[3].parse().map_err(|_| "Invalid length")?,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            return Ok(());
        }
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(native_sql_in::policy()?.runtime_threads.get())
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(native_sql_in::run(&args))
    })();
    if result.is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("Polling source stopped; inspect the fixed package outcome");
        std::process::ExitCode::FAILURE
    }
}
