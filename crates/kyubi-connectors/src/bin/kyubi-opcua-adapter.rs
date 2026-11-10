//! Native package executable; runtime state belongs to its reviewed invocation.
use kyubi_connectors::opcua::package;
use std::process::ExitCode;

fn run() -> Result<(), String> {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    if arguments
        .first()
        .is_some_and(|argument| argument == "--package-manifest")
    {
        // Immutable manifest-emission grammar: flag, artifact, hash, byte length.
        if arguments.len() != 4 {
            return Err("Manifest emission needs artifact, SHA-256 and byte length".into());
        }
        let bytes = arguments[3]
            .parse()
            .map_err(|_| "Invalid artifact length")?;
        let manifest = package::manifest(arguments[1].clone(), arguments[2].clone(), bytes)?;
        print!(
            "{}",
            toml::to_string(&manifest).map_err(|_| "Cannot encode package manifest")?
        );
        return Ok(());
    }
    let limits = package::arguments(&arguments)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot start package runtime")?
        .block_on(package::serve(limits))
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => {
            eprintln!(
                "Native package stopped; check its reviewed invocation and fixed protocol outcome. Details withheld."
            );
            ExitCode::FAILURE
        }
    }
}
