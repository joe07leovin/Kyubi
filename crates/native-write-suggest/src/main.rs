//! Rule write suggestions destination package.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: native_write_suggest::manifest,
        runtime: kyubi_package::Runtime::CurrentThread,
        stop: kyubi_package::Stop::Withheld(
            "Rule write suggestions stopped; inspect the fixed package outcome",
        ),
        serve: |args: Vec<String>| async move {
            if !args.is_empty() {
                return Err("Unexpected package arguments".into());
            }
            let delivery = native_write_suggest::DOCUMENTS.delivery()?;
            kyubi_sink_process::server::serve(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &mut native_write_suggest::Native::default(),
                delivery,
            )
            .await
            .map_err(|e| e.to_string())
        },
    })
}
