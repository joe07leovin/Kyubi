//! CSV file destination package process.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|arg| arg == "--package-manifest") {
            if args.len() != 4 {
                return Err("Expected artifact, fingerprint and length".into());
            }
            let manifest = native_csv_out::manifest(
                args[1].clone(),
                args[2].clone(),
                args[3].parse().map_err(|_| "Invalid length")?,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            return Ok(());
        }
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(native_csv_out::policy()?.runtime_threads.get())
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(native_csv_out::run(&args))
    })();
    if result.is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("CSV file package stopped");
        std::process::ExitCode::FAILURE
    }
}
