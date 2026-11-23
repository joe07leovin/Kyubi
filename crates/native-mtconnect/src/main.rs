//! Copy/rename this entry point; replace only the package-specific backend and simulator.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: native_mtconnect::manifest,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(native_mtconnect::policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Withheld("Source stopped; inspect the fixed package outcome"),
        serve: |args: Vec<String>| async move { native_mtconnect::run(&args).await },
    })
}
