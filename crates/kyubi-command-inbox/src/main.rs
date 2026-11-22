//! The folder command-intake package: `--package-manifest` prints its manifest; otherwise it
//! serves the gateway pipe.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: kyubi_command_inbox::manifest,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(kyubi_command_inbox::policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Said(Some("Folder command intake stopped")),
        serve: |_args: Vec<String>| async move {
            let policy = kyubi_command_inbox::policy()?;
            kyubi_write_process::package::serve_intake(
                tokio::io::stdin(),
                tokio::io::stdout(),
                policy.frame_bytes,
                kyubi_command_inbox::open,
            )
            .await
            .map_err(|e| e.to_string())
        },
    })
}
