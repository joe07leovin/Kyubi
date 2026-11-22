//! The ClamAV scan package: `--package-manifest` prints its manifest; `--scan` checks the file
//! on standard input and prints one verdict.
use kyubi_adapter_contract::adapter_scan::{SCAN_ARGUMENT, SETTINGS_ENV, Verdict};
use std::io::{Read, Write};

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--package-manifest") {
        let [_, path, sha256, bytes] = args.as_slice() else {
            eprintln!("Expected artifact, fingerprint and length");
            return std::process::ExitCode::FAILURE;
        };
        return match bytes
            .parse()
            .map_err(|_| "Invalid length".to_owned())
            .and_then(|b| native_clamav_scan::manifest(path.clone(), sha256.clone(), b))
            .and_then(|m| toml::to_string(&m).map_err(|e| e.to_string()))
        {
            Ok(text) => {
                print!("{text}");
                std::process::ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    if args.first().map(String::as_str) != Some(SCAN_ARGUMENT) {
        eprintln!("Unexpected package arguments");
        return std::process::ExitCode::FAILURE;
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
    if std::io::stdout().write_all(text.as_bytes()).is_err() {
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
