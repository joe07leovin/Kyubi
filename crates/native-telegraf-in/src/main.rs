//! Copy/rename this entry point; replace only the package-specific backend and simulator.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: native_telegraf_in::manifest,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(native_telegraf_in::policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Withheld(
            "HTTP source stopped; inspect the fixed package outcome",
        ),
        serve: |args: Vec<String>| async move { native_telegraf_in::run(&args).await },
    })
}
