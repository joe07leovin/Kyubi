//! Copy/rename this entry point; replace only the package-specific backend and simulator.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: native_melsec_mc::manifest,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(native_melsec_mc::policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Withheld("Source stopped; inspect the fixed package outcome"),
        serve: |args: Vec<String>| async move { native_melsec_mc::run(&args).await },
    })
}
