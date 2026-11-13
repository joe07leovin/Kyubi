//! OpenTelemetry (OTLP/HTTP logs) destination package entry point and loopback simulator.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|arg| arg == "--package-manifest") {
            if args.len() != 4 {
                return Err("Expected artifact, fingerprint and length".into());
            }
            let manifest = native_otlp::manifest(
                args[1].clone(),
                args[2].clone(),
                args[3].parse().map_err(|_| "Invalid length")?,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            return Ok(());
        }
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(native_otlp::policy()?.runtime_threads.get())
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(native_otlp::run(&args))
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        // Only the simulator prints its cause; the package never echoes session text.
        Err(cause) if args.first().is_some_and(|arg| arg == "--simulate") => {
            eprintln!("OTLP simulator stopped: {cause}");
            std::process::ExitCode::FAILURE
        }
        Err(_) => {
            eprintln!("OTLP package stopped; inspect the destination status");
            std::process::ExitCode::FAILURE
        }
    }
}
