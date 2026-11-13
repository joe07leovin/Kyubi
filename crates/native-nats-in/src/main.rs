//! NATS JetStream consume-in package entry point: manifest, source server, loopback
//! simulator or fixture publisher.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|arg| arg == "--package-manifest") {
            if args.len() != 4 {
                return Err("Expected artifact, fingerprint and length".into());
            }
            let manifest = native_nats_in::manifest(
                args[1].clone(),
                args[2].clone(),
                args[3].parse().map_err(|_| "Invalid length")?,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            return Ok(());
        }
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(native_nats_in::policy()?.runtime_threads.get())
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(native_nats_in::run(&args))
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        // Only the fixtures print their cause; the package never echoes session text.
        Err(cause)
            if args
                .first()
                .is_some_and(|arg| arg == "--simulate" || arg == "--publish") =>
        {
            eprintln!("NATS fixture stopped: {cause}");
            std::process::ExitCode::FAILURE
        }
        Err(_) => {
            eprintln!("NATS consume-in stopped; inspect the source status");
            std::process::ExitCode::FAILURE
        }
    }
}
