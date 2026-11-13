//! Installed OPC UA write package entry point.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|arg| arg == "--package-manifest") {
            if args.len() != 4 {
                return Err("Expected artifact, fingerprint and length".into());
            }
            let manifest = kyubi_opcua_write::manifest(
                args[1].clone(),
                args[2].clone(),
                args[3].parse().map_err(|_| "Invalid length")?,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            return Ok(());
        }
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(async {
                kyubi_write_process::server::serve_stdio(&mut kyubi_opcua_write::Package::default())
                    .await
                    .map_err(|e| e.to_string())
            })
    })();
    if result.is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("Write package stopped; inspect the gateway outcome");
        std::process::ExitCode::FAILURE
    }
}
