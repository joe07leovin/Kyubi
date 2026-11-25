//! The read-only OPC DA source package.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: native_opcda_read::manifest,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(native_opcda_read::policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Withheld("Source stopped; inspect the fixed package outcome"),
        serve: |args: Vec<String>| async move { native_opcda_read::run(&args).await },
    })
}
