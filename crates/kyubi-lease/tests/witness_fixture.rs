//! A witness package for the lease tests (audit N02), the same on Linux, macOS and Windows: it
//! reads the open frame, says `ready`, then answers each request as its open settings' `mode`
//! says. Honest, or slow, killed, garbage, too large, another request's answer, another place,
//! or a generation going back. EXAMPLE names only. Not a test: the tests start it as a package.
#![allow(clippy::unwrap_used)]

use std::io::{BufRead as _, Write as _};

fn main() {
    // Run by `cargo test` as a test: nothing to do. Started as a package, its environment is
    // cleared by the host (kyubi-process), so cargo's variables are not there.
    if std::env::var_os("CARGO_MANIFEST_DIR").is_some() {
        return;
    }
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let mut out = std::io::stdout().lock();
    let Some(Ok(open)) = lines.next() else { return };
    let open: serde_json::Value = serde_json::from_str(&open).unwrap();
    let mode = open["settings"]["mode"]
        .as_str()
        .unwrap_or("honest")
        .to_owned();
    let place = if mode == "elsewhere" {
        "other.example:1"
    } else {
        "witness.example:8883"
    };
    let mut say = |line: &str| {
        out.write_all(line.as_bytes()).unwrap();
        out.write_all(b"\n").unwrap();
        out.flush().unwrap();
    };
    say(&serde_json::json!({"frame": "ready", "place": place}).to_string());
    let mut n = 0_u64;
    for line in lines {
        let Ok(line) = line else { return };
        n += 1;
        let id = serde_json::from_str::<serde_json::Value>(&line).unwrap()["id"]
            .as_u64()
            .unwrap();
        let granted = |generation: u64| {
            serde_json::json!({"frame": "answer", "id": id, "answer": "granted",
                "holder": "box-a", "generation": generation})
            .to_string()
        };
        match (mode.as_str(), n) {
            ("honest" | "elsewhere", _) | ("slow" | "killed", 1) => say(&granted(1)),
            ("other-id", _) => say(
                &serde_json::json!({"frame": "answer", "id": 999, "answer": "granted",
                    "holder": "box-a", "generation": 1})
                .to_string(),
            ),
            // Longer than the host's frame limit, with no newline in it.
            ("huge", _) => say(&"x".repeat(6_000)),
            ("garbage", _) => say("{not a frame"),
            // Never answers again.
            ("slow", _) => std::thread::sleep(std::time::Duration::from_secs(600)),
            // Dies in the middle of a request.
            ("killed", _) => std::process::exit(1),
            ("backwards", 1) => say(&granted(5)),
            ("backwards", _) => say(&granted(3)),
            _ => std::process::exit(2),
        }
    }
}
