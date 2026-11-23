//! Installed FINS package entry point.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: kyubi_fins::package::manifest,
        runtime: kyubi_package::Runtime::CurrentThread,
        stop: kyubi_package::Stop::Withheld(
            "FINS package stopped; inspect the fixed source outcome. Details withheld.",
        ),
        serve: |args: Vec<String>| async move {
            let limits = kyubi_fins::package::arguments(&args)?;
            kyubi_fins::package::serve(limits).await
        },
    })
}
