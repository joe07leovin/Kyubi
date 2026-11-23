//! Installed producer entry point; diagnostics are fixed and contain no secrets.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: kyubi_kafka::manifest,
        runtime: kyubi_package::Runtime::CurrentThread,
        stop: kyubi_package::Stop::Withheld("Destination package stopped; details withheld"),
        serve: |args: Vec<String>| async move {
            if !args.is_empty() {
                return Err("Unexpected package arguments".into());
            }
            let policy = kyubi_kafka::policy()?;
            let mut producer = kyubi_kafka::Producer::new(policy.clone());
            kyubi_sink_process::server::serve(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &mut producer,
                policy,
            )
            .await
            .map_err(|_| "Destination package stopped".into())
        },
    })
}
