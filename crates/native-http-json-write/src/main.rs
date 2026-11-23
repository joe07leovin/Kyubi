//! The generic HTTP JSON business write package: `--package-manifest` prints its manifest;
//! otherwise it serves one business point on the gateway pipe.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: native_http_json_write::manifest,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(native_http_json_write::policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Said(Some("Business write stopped")),
        serve: |_args: Vec<String>| async move {
            let policy = native_http_json_write::policy()?;
            kyubi_write_process::package::serve_driver(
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
            )
            .await
            .map_err(|e| e.to_string())
        },
    })
}
