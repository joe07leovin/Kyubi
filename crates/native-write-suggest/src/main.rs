//! Rule write suggestions destination package.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|arg| arg == "--package-manifest") {
            if args.len() != 4 {
                return Err("Expected artifact, fingerprint and length".into());
            }
            let manifest = native_write_suggest::manifest(
                args[1].clone(),
                args[2].clone(),
                args[3].parse().map_err(|_| "Invalid length")?,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            return Ok(());
        }
        if !args.is_empty() {
            return Err("Unexpected package arguments".into());
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(kyubi_sink_process::server::serve(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &mut native_write_suggest::Native::default(),
                native_write_suggest::DOCUMENTS.delivery()?,
            ))
            .map_err(|e| e.to_string())
    })();
    if result.is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("Rule write suggestions stopped; inspect the fixed package outcome");
        std::process::ExitCode::FAILURE
    }
}
