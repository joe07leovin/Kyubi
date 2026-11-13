//! Installed read-only names reader entry point.
fn main() -> std::process::ExitCode {
    match (template_names::setup(), template_names::limits()) {
        (Ok(setup), Ok(limits)) => kyubi_names::main(
            setup,
            env!("CARGO_PKG_VERSION"),
            limits,
            template_names::extract,
        ),
        _ => {
            eprintln!("Invalid reader declaration or policy");
            std::process::ExitCode::FAILURE
        }
    }
}
