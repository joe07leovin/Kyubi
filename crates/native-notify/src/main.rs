//! Rule notifications destination package.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: native_notify::manifest,
        runtime: kyubi_package::Runtime::CurrentThread,
        stop: kyubi_package::Stop::Withheld(
            "Notifications stopped; inspect the fixed package outcome",
        ),
        serve: |args: Vec<String>| async move {
            if !args.is_empty() {
                return Err("Unexpected package arguments".into());
            }
            let delivery = native_notify::DOCUMENTS.delivery()?;
            kyubi_sink_process::server::serve(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &mut native_notify::Native::default(),
                delivery,
            )
            .await
            .map_err(|e| e.to_string())
        },
    })
}
