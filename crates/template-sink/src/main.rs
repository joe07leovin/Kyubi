//! Copy/rename this entry point; replace only the package-specific backend and simulator.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: template_sink::manifest,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(template_sink::policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Withheld("Template stopped; inspect the fixed package outcome"),
        serve: |args: Vec<String>| async move { template_sink::run(&args).await },
    })
}
