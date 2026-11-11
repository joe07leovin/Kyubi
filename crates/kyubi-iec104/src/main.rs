//! Installed IEC 104 package entry point.
use kyubi_iec104::package;
use std::process::ExitCode;

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "--package-manifest") {
        if args.len() != 4 {
            return Err("Expected artifact, SHA-256 and byte length".into());
        }
        let manifest = package::manifest(
            args[1].clone(),
            args[2].clone(),
            args[3].parse().map_err(|_| "Invalid length")?,
        )?;
        print!(
            "{}",
            toml::to_string(&manifest).map_err(|_| "Invalid manifest")?
        );
        return Ok(());
    }
    let limits = package::arguments(&args)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Runtime unavailable")?
        .block_on(package::serve(limits))
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => {
            eprintln!(
                "IEC 104 package stopped; inspect the fixed source outcome. Details withheld."
            );
            ExitCode::FAILURE
        }
    }
}
