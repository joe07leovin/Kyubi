//! Installed producer entry point; diagnostics are fixed and contain no secrets.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|v| v == "--package-manifest") {
            if args.len() != 4 {
                return Err("Invalid artifact inventory".into());
            }
            let manifest = kyubi_kafka::manifest(
                args[1].clone(),
                args[2].clone(),
                args[3].parse().map_err(|_| "Invalid artifact length")?,
            )?;
            print!(
                "{}",
                toml::to_string(&manifest).map_err(|_| "Invalid manifest")?
            );
            return Ok(());
        }
        if !args.is_empty() {
            return Err("Unexpected package arguments".into());
        }
        let policy = kyubi_kafka::policy()?;
        let mut producer = kyubi_kafka::Producer::new(policy.clone());
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Runtime unavailable")?
            .block_on(kyubi_sink_process::server::serve(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &mut producer,
                policy,
            ))
            .map_err(|_| "Destination package stopped".into())
    })();
    if result.is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("Destination package stopped; details withheld");
        std::process::ExitCode::FAILURE
    }
}
