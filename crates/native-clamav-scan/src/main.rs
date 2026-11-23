//! The ClamAV scan package: `--package-manifest` prints its manifest; `--scan` checks the file
//! on standard input and prints one verdict.
use kyubi_adapter_contract::adapter_scan::{SCAN_ARGUMENT, SETTINGS_ENV, Verdict};
use std::io::{Read, Write};

fn main() -> std::process::ExitCode {
    kyubi_package::main_blocking(kyubi_package::Package {
        manifest: native_clamav_scan::manifest,
        runtime: kyubi_package::Runtime::CurrentThread,
        stop: kyubi_package::Stop::Said(None),
        serve: scan,
    })
}

/// One verdict for the file on standard input.
fn scan(args: Vec<String>) -> Result<(), String> {
    if args.first().map(String::as_str) != Some(SCAN_ARGUMENT) {
        return Err("Unexpected package arguments".into());
    }
    let verdict =
        match native_clamav_scan::Settings::parse(&std::env::var(SETTINGS_ENV).unwrap_or_default())
        {
            Err(reason) => Verdict::Unavailable { reason },
            Ok(settings) => {
                let mut bytes = Vec::new();
                match std::io::stdin().read_to_end(&mut bytes) {
                    Ok(_) => native_clamav_scan::scan(&settings, &bytes),
                    Err(_) => Verdict::Unavailable {
                        reason: "the file could not be read".into(),
                    },
                }
            }
        };
    let text = serde_json::to_string(&verdict).unwrap_or_default();
    // A closed output says nothing and fails, as before.
    std::io::stdout()
        .write_all(text.as_bytes())
        .map_err(|_| String::new())
}
