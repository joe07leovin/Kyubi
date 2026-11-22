//! The SQL source package: serves the source exchange, prints its manifest, or checks a
//! profile against a dialect without touching a database.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        match args.first().map(String::as_str) {
            Some("--package-manifest") => {
                if args.len() != 4 {
                    return Err("Expected artifact, fingerprint and length".into());
                }
                let manifest = native_sql_in::manifest(
                    args[1].clone(),
                    args[2].clone(),
                    args[3].parse().map_err(|_| "Invalid length")?,
                )?;
                print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
                Ok(())
            }
            Some("--check") => {
                let [_, file, dialect] = args.as_slice() else {
                    return Err("Usage: native-sql-in --check <profile.toml> <dialect>".into());
                };
                let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
                let dialect = native_sql_in::profile::Dialect::named(dialect).map_err(|e| e.0)?;
                let limits = native_sql_in::profile::limits().map_err(|e| e.0)?;
                let profile =
                    native_sql_in::profile::Profile::parse(&text, None).map_err(|e| e.0)?;
                let plans = profile.plans(&dialect, &limits).map_err(|e| e.0)?;
                for plan in plans {
                    println!(
                        "{}: {}",
                        plan.read.id,
                        plan.first_sql(&dialect, limits.rows_per_poll)
                            .map_err(|e| e.0)?
                    );
                }
                println!(
                    "Profile {} is read only and ready for {}",
                    profile.id, dialect.id
                );
                Ok(())
            }
            _ => tokio::runtime::Builder::new_multi_thread()
                .worker_threads(native_sql_in::policy()?.runtime_threads.get())
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?
                .block_on(native_sql_in::run(&args)),
        }
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("{reason}");
            std::process::ExitCode::FAILURE
        }
    }
}
