//! Installed IEC 104 package entry point.
fn main() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: kyubi_iec104::package::manifest,
        runtime: kyubi_package::Runtime::CurrentThread,
        stop: kyubi_package::Stop::Withheld(
            "IEC 104 package stopped; inspect the fixed source outcome. Details withheld.",
        ),
        serve: |args: Vec<String>| async move {
            let limits = kyubi_iec104::package::arguments(&args)?;
            kyubi_iec104::package::serve(limits).await
        },
    })
}
