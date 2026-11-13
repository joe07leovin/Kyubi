//! Installed read-only names reader entry point.
fn main() -> std::process::ExitCode {
    match (kyubi_cx_names::setup(), kyubi_cx_names::limits()) {
        (Ok(setup), Ok(limits)) => kyubi_names::main(
            setup,
            env!("CARGO_PKG_VERSION"),
            limits,
            kyubi_cx_names::extract,
        ),
        _ => {
            eprintln!("Invalid reader declaration or policy");
            std::process::ExitCode::FAILURE
        }
    }
}
