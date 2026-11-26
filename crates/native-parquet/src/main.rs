//! Native rolling Parquet output entry point.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: native_parquet::manifest,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(native_parquet::policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Withheld(
            "Parquet output stopped; inspect the destination outcome",
        ),
        serve: native_parquet::run,
    })
}
