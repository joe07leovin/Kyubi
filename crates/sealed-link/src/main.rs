//! Installed package entry point; diagnostics never format private input.
fn main() -> std::process::ExitCode {
    let result = entry();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("Expected --package-manifest artifact fingerprint length, or no arguments")]
    Arguments,
    #[error("Invalid artifact length: {0}")]
    Length(#[from] std::num::ParseIntError),
    #[error("Package failed: {0}")]
    Package(#[from] sealed_link::Error),
    #[error("Cannot encode manifest: {0}")]
    Manifest(#[from] toml::ser::Error),
}
fn entry() -> Result<(), Error> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.is_empty() {
        sealed_link::run()?;
    } else if args.len() == 4 && args[0] == "--package-manifest" {
        print!(
            "{}",
            toml::to_string(&sealed_link::manifest(
                args[1].clone(),
                args[2].clone(),
                args[3].parse()?
            )?)?
        );
    } else {
        return Err(Error::Arguments);
    }
    Ok(())
}
