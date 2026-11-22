//! The Sparkplug B write-driver package: `--package-manifest` prints its
//! manifest; otherwise it serves one target on the gateway pipe.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: kyubi_sparkplug_write::package::manifest,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(kyubi_sparkplug_write::package::policy()?
                .runtime_threads
                .get())
        }),
        stop: kyubi_package::Stop::Said(Some("Sparkplug write driver stopped")),
        serve: |_args: Vec<String>| async move {
            let policy = kyubi_sparkplug_write::package::policy()?;
            kyubi_write_process::package::serve_driver(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &policy.adapter,
                policy.frame_bytes,
                |channel, open| async move { kyubi_sparkplug_write::package::open(channel, &open) },
            )
            .await
            .map_err(|e| e.to_string())
        },
    })
}
