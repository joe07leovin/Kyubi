//! The read-only EtherNet/IP source package.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: native_cip_read::manifest,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(native_cip_read::policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Withheld("Source stopped; inspect the fixed package outcome"),
        serve: |args: Vec<String>| async move { native_cip_read::run(&args).await },
    })
}
