//! The Sparkplug B write-driver package: `--package-manifest` prints its
//! manifest; otherwise it serves one target on the gateway pipe.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|arg| arg == "--package-manifest") {
            let [_, path, sha256, bytes] = args.as_slice() else {
                return Err("Expected artifact, fingerprint and length".into());
            };
            let manifest = kyubi_sparkplug_write::package::manifest(
                path.clone(),
                sha256.clone(),
                bytes.parse().map_err(|_| "Invalid length")?,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            return Ok(());
        }
        let policy = kyubi_sparkplug_write::package::policy()?;
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(policy.runtime_threads.get())
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(kyubi_write_process::package::serve_driver(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &policy.adapter,
                policy.frame_bytes,
                |channel, open| async move { kyubi_sparkplug_write::package::open(channel, &open) },
            ))
            .map_err(|e| e.to_string())
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Sparkplug write driver stopped: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
