//! Copy/rename this entry point; replace only the backend and simulator.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|arg| arg == "--package-manifest") {
            if args.len() != 4 {
                return Err("Expected artifact, fingerprint and length".into());
            }
            let manifest = template_write::manifest(
                args[1].clone(),
                args[2].clone(),
                args[3].parse().map_err(|_| "Invalid length")?,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            return Ok(());
        }
        let policy = template_write::policy()?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(policy.runtime_threads.get())
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        if args.first().is_some_and(|arg| arg == "--simulate") {
            let [_, endpoint, address] = args.as_slice() else {
                return Err("Expected --simulate <host:port> <address>".into());
            };
            return runtime.block_on(async {
                let listener = tokio::net::TcpListener::bind(endpoint)
                    .await
                    .map_err(|e| e.to_string())?;
                let local = listener.local_addr().map_err(|e| e.to_string())?;
                println!("READY {local}");
                template_write::simulate(
                    listener,
                    template_write::Device::new(address, policy.initial_value),
                    policy.line_bytes,
                )
                .await;
                Ok(())
            });
        }
        runtime.block_on(async {
            kyubi_write_process::server::serve_stdio(&mut template_write::Native::default())
                .await
                .map_err(|e| e.to_string())
        })
    })();
    if result.is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("Template stopped; inspect the fixed package outcome");
        std::process::ExitCode::FAILURE
    }
}
