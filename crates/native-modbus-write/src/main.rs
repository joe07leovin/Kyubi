//! The Modbus TCP write-driver package: `--package-manifest` prints its manifest; otherwise it
//! serves one target on the gateway pipe.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: native_modbus_write::manifest,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(native_modbus_write::policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Said(Some("Modbus write driver stopped")),
        serve: |_args: Vec<String>| async move {
            let policy = native_modbus_write::policy()?;
            kyubi_write_process::package::serve_driver(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &policy.adapter,
                policy.frame_bytes,
                |channel, open| async move { native_modbus_write::open(channel, &open) },
            )
            .await
            .map_err(|e| e.to_string())
        },
    })
}
