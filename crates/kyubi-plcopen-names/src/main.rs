//! Installed read-only names reader entry point.
fn main() -> std::process::ExitCode {
    match (kyubi_plcopen_names::setup(), kyubi_plcopen_names::limits()) {
        (Ok(setup), Ok(limits)) => kyubi_names::main(
            setup,
            env!("CARGO_PKG_VERSION"),
            limits,
            kyubi_plcopen_names::extract,
        ),
        _ => {
            eprintln!("Invalid reader declaration or policy");
            std::process::ExitCode::FAILURE
        }
    }
}
