//! The generic HTTP JSON business write package: `--package-manifest` prints its manifest;
//! otherwise it serves one business point on the gateway pipe.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|arg| arg == "--package-manifest") {
            let [_, path, sha256, bytes] = args.as_slice() else {
                return Err("Expected artifact, fingerprint and length".into());
            };
            let manifest = native_http_json_write::manifest(
                path.clone(),
                sha256.clone(),
                bytes.parse().map_err(|_| "Invalid length")?,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            return Ok(());
        }
        let policy = native_http_json_write::policy()?;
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
                |channel, open| async move {
                    let secrets = open.secrets.clone();
                    native_http_json_write::open(&channel, &open, &mut |reference| {
                        secrets
                            .get(reference)
                            .map(str::to_owned)
                            .ok_or_else(|| "the gateway named no such credential".to_owned())
                    })
                },
            ))
            .map_err(|e| e.to_string())
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Business write stopped: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
