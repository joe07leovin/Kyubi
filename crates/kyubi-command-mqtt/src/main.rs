//! The MQTT command-intake package: `--package-manifest` prints its manifest;
//! otherwise it serves the gateway pipe.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|arg| arg == "--package-manifest") {
            let [_, path, sha256, bytes] = args.as_slice() else {
                return Err("Expected artifact, fingerprint and length".into());
            };
            let manifest = kyubi_command_mqtt::package::manifest(
                path.clone(),
                sha256.clone(),
                bytes.parse().map_err(|_| "Invalid length")?,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            return Ok(());
        }
        let policy = kyubi_command_mqtt::package::policy()?;
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(policy.runtime_threads.get())
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(kyubi_write_process::package::serve_intake(
                tokio::io::stdin(),
                tokio::io::stdout(),
                policy.frame_bytes,
                kyubi_command_mqtt::package::open,
            ))
            .map_err(|e| e.to_string())
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("MQTT command intake stopped: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
